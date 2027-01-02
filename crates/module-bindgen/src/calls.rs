//! The calls that a script can make, as rustc's trait solver sees them with the traits of `luau-vm`.

use std::{
    collections::{BTreeMap, HashMap},
    iter,
    ops::ControlFlow,
};

use heck::ToSnakeCase;
use rustc_attr_ir::lang_items::LangItem;
use rustc_hir::{
    Mutability,
    def::{DefKind, Res},
    def_id::{CRATE_DEF_ID, CrateNum, DefId},
};
use rustc_infer::infer::{BoundRegionConversionTime::FnCall, InferCtxt};
use rustc_middle::ty::{
    self, AdtDef, BottomUpFolder, FnSig, GenericArg, GenericArgsRef, IntTy, Ty, TyCtxt,
    TypeFoldable, TypeSuperVisitable, TypeVisitable, TypeVisitableExt, TypeVisitor, TypingEnv,
    UintTy,
    fast_reject::{TreatParams, simplify_type},
    print::with_no_trimmed_paths,
};
use rustc_span::{DUMMY_SP, Ident, Symbol, kw, sym};
use rustc_trait_selection::{
    infer::InferCtxtExt,
    traits::{
        FulfillmentError, ImplSource, Obligation, ObligationCause, ObligationCtxt,
        SelectionContext, TraitErrors, elaborate,
    },
};

use crate::{
    names::{Named, Target, Through},
    plan::{
        Binding, Definition, HeldType, LuauType, Needs, NotNative, Parameter, System, Systems,
        Type, is_luau_name, names_in,
    },
    rustc::{short, solve},
    source::{Alternatives, Fitting, Host, InSource, Passed, Returns, Room},
};

/// What decides about a call: five traits, Rust's own `Error` and four of `luau-vm`, three types of `luau-vm`, the public paths of
/// types, and the system that rustc works for.
pub struct Calls<'tcx> {
    tcx: TyCtxt<'tcx>,
    argument: DefId,
    value: DefId,
    function: DefId,
    error: DefId,
    /// Those of Rust's containers for which `luau-vm` can say whether there is memory.
    container: DefId,
    /// `luau-vm`'s `Item`, which stands for a type that the script chooses.
    item: Ty<'tcx>,
    /// Its `Anything`, for a value that a function only takes.
    anything: AdtDef<'tcx>,
    /// A type of `luau-vm` that nobody can order or hash.
    without_order: Ty<'tcx>,
    /// The types that the crate has a public name for, also those of other crates.
    paths_of_types: HashMap<DefId, String>,
    system: System,
    /// `None` if no native module is planned.
    native: Option<NativeTraits>,
}

/// The traits of `neoc-module` that say what a native module can take and give.
struct NativeTraits {
    argument: DefId,
    value: DefId,
    /// Rust's `Send`, which says whether a future can run on another thread.
    send: DefId,
    /// `neoc-module`'s `Item`, which the source for a native module has where the bindings have that of `luau-vm`. Without
    /// one, rustc refuses that source.
    item: Option<DefId>,
    /// Whether it has `block_on`, which it only does with its feature `async`.
    has_block_on: bool,
}

/// Functions of Rust itself that abort the program: a type by whose name rustc knows the crate, and the path in that crate.
/// Another function that calls one of them is still offered, because its signature does not say so. `std::process::exit` is
/// none: it ends the program as a script may want it.
const ABORTING: &[(Symbol, &str)] = &[
    (KNOWN_IN_ALLOC, "::alloc::handle_alloc_error"),
    (KNOWN_IN_STD, "::process::abort"),
];

/// Names of functions that get memory for as many as a script says, and end the program without it. They only count for a type of
/// Rust itself that also has a `try_reserve`.
const RESERVING: [&str; 6] = [
    "reserve",
    "reserve_exact",
    "resize",
    "with_capacity",
    "with_capacity_and_hasher",
    "with_capacity_in",
];

/// A type that rustc knows by name, and that is in the crate `alloc`.
const KNOWN_IN_ALLOC: Symbol = sym::Vec;
const KNOWN_IN_STD: Symbol = sym::HashMap;

/// How far rustc and `luau-vm` agreed to a call before one of them refused it, in this order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Arguments,
    Result,
    Error,
    Whole,
}

enum Stop<'tcx> {
    /// The types do not fit this bound of the function.
    Unfit(String),
    Refused(Stage, String),
    /// The caller has to choose one of these types, if no other argument decides it.
    Open(Vec<Ty<'tcx>>),
    /// No argument has decided it.
    StillOpen,
}

/// What an attempt does about an argument whose type rustc does not know yet.
#[derive(Clone, Copy, PartialEq)]
enum Choice<'tcx> {
    Type(Ty<'tcx>),
    LeftToOthers,
}

impl<'tcx> Calls<'tcx> {
    pub fn new(
        tcx: TyCtxt<'tcx>,
        luau_vm: CrateNum,
        neoc_module: Option<CrateNum>,
        paths_of_types: HashMap<DefId, String>,
        system: System,
    ) -> Result<Self, String> {
        let find_in = |krate: CrateNum, name: &str| {
            let mut traits = tcx.traits(krate).iter().copied();
            let found = traits.find(|&id| tcx.item_name(id).as_str() == name);
            let of_crate = tcx.crate_name(krate);
            found.ok_or_else(|| format!("the crate `{of_crate}` has no trait `{name}`"))
        };
        let find = |name: &str| find_in(luau_vm, name);
        // Also what the crate has from another one.
        let child_of = |krate: CrateNum, kind: DefKind, name: &str| {
            let mut all = tcx.module_children(krate.as_def_id()).iter();
            let found = all.find_map(|child| match child.res {
                Res::Def(of_kind, id) if of_kind == kind && child.ident.as_str() == name => {
                    Some(id)
                }
                _ => None,
            });
            let of_crate = tcx.crate_name(krate);
            found.ok_or_else(|| format!("the crate `{of_crate}` has no public item `{name}`"))
        };
        let native = neoc_module.map(|krate| {
            Ok::<_, String>(NativeTraits {
                item: child_of(krate, DefKind::Struct, "Item").ok(),
                argument: find_in(krate, "Argument")?,
                value: find_in(krate, "Value")?,
                send: tcx
                    .get_diagnostic_item(sym::Send)
                    .ok_or("this Rust has no trait `Send`")?,
                has_block_on: tcx.module_children(krate.as_def_id()).iter().any(|child| {
                    matches!(child.res, Res::Def(DefKind::Fn, _))
                        && child.ident.as_str() == "block_on"
                }),
            })
        });
        let find_struct = |name: &str| {
            let id = child_of(luau_vm, DefKind::Struct, name)?;
            Ok::<_, String>(tcx.adt_def(id))
        };
        let item = Ty::new_adt(tcx, find_struct("Item")?, ty::List::empty());
        let of_item = tcx.mk_args(&[item.into()]);
        let error = tcx.get_diagnostic_item(Symbol::intern("Error"));
        Ok(Self {
            tcx,
            argument: find("Argument")?,
            value: find("Value")?,
            function: find("Function")?,
            error: error.ok_or("this Rust has no trait `Error`")?,
            // `luau-vm` has it from `neoc-module`.
            container: child_of(luau_vm, DefKind::Trait, "Container")?,
            item,
            anything: find_struct("Anything")?,
            without_order: Ty::new_adt(tcx, find_struct("Object")?, of_item),
            paths_of_types,
            system,
            native: native.transpose()?,
        })
    }

    /// The bindings for each choice of types that fits, or why there is none.
    pub fn of(&self, id: DefId, path: &str, through: Through) -> Result<Vec<Alternatives>, String> {
        if let Some(reason) = self.reason_against(id) {
            return Err(reason);
        }
        let mut found: Vec<Alternatives> = Vec::new();
        let mut reasons = Reasons::default();
        let mut pending = vec![Vec::new()];
        while let Some(chosen) = pending.pop() {
            let bindings = solve(self.tcx, |infcx| {
                Call::new(self, infcx, id, path).bindings(through, &chosen)
            });
            let gives_up = || {
                let reason = "rustc gives up on its bounds".to_owned();
                Err(Stop::Refused(Stage::Arguments, reason))
            };
            match bindings.unwrap_or_else(gives_up) {
                Ok(bindings) => {
                    // One choice can leave to rustc what another one tries.
                    let mut others = found.iter().map(|other| &other.best.source);
                    if !others.any(|other| *other == bindings.best.source) {
                        found.push(bindings);
                    }
                }
                Err(Stop::Open(types)) => {
                    // Even a later argument can decide the type, so each is also left to the others. That
                    // is cheap enough: `luau-vm` passes at most eight, so 9,841 attempts in half a second.
                    let choices = types.into_iter().map(Choice::Type);
                    let choices = choices.chain([Choice::LeftToOthers]);
                    let with = |choice| [&chosen[..], &[choice]].concat();
                    pending.extend(choices.rev().map(with));
                }
                Err(Stop::StillOpen) => {}
                // The attempts that choose every type give the reasons.
                Err(Stop::Unfit(_)) if chosen.contains(&Choice::LeftToOthers) => {}
                Err(Stop::Unfit(bound)) => reasons.add_unfit(bound),
                Err(Stop::Refused(stage, reason)) => reasons.add_refused(stage, reason),
            }
        }
        if found.is_empty() {
            Err(reasons.best())
        } else {
            Ok(found)
        }
    }

    /// Why nobody can call it, whatever the types are. `luau-vm` limits the number of arguments, and so
    /// the number of choices too.
    fn reason_against(&self, id: DefId) -> Option<String> {
        let tcx = self.tcx;
        let signature = self.written(id);
        let attributes = tcx.codegen_fn_attrs(id);
        if tcx.trait_of_assoc(id).is_some() {
            return Some("it belongs to a trait".to_owned());
        }
        if self.aborts(id) {
            return Some("it aborts the program".to_owned());
        }
        if self.has_try_reserve_alternative(id) {
            return Some(
                "it aborts the program if there is too little memory, and `try_reserve` fails instead"
                    .to_owned(),
            );
        }
        if signature.safety().is_unsafe() && !attributes.safe_target_features {
            return Some("it is unsafe".to_owned());
        }
        if !tcx.is_target_feature_call_safe(&attributes.target_features, &[]) {
            return Some(
                "only code with the same `#[target_feature]` can call it safely".to_owned(),
            );
        }
        if tcx.asyncness(id).is_async() && tcx.generics_of(id).requires_monomorphization(tcx) {
            return Some("it is async, and its caller chooses types".to_owned());
        }
        if signature.c_variadic() {
            return Some("it takes any number of arguments, as in C".to_owned());
        }
        if !self.supports_arity(signature.inputs().len()) {
            return Some("it takes more arguments than `luau-vm` passes".to_owned());
        }
        None
    }

    fn aborts(&self, id: DefId) -> bool {
        let path = self.tcx.def_path(id).to_string_no_crate_verbose();
        ABORTING
            .iter()
            .any(|(of_crate, aborting)| path == *aborting && self.is_in_crate_with(*of_crate, id))
    }

    /// Whether it is in the crate that defines the type that rustc knows by this name.
    fn is_in_crate_with(&self, known_type: Symbol, id: DefId) -> bool {
        let known = self.tcx.get_diagnostic_item(known_type);
        known.is_some_and(|known| known.krate == id.krate)
    }

    /// Whether it gets memory for as many as a script says and cannot fail, of a type of Rust itself that also has a `try_reserve`.
    /// Then a script loses nothing without it. What the functions of other crates do, their names do not say.
    fn has_try_reserve_alternative(&self, id: DefId) -> bool {
        let tcx = self.tcx;
        let name = tcx.item_name(id);
        let reserves_memory = RESERVING.contains(&name.as_str());
        let is_of_rust = [KNOWN_IN_ALLOC, KNOWN_IN_STD]
            .iter()
            .any(|of_crate| self.is_in_crate_with(*of_crate, id));
        if !(reserves_memory && is_of_rust) {
            return false;
        }
        let Some(impl_id) = tcx.inherent_impl_of_assoc(id) else {
            return false;
        };
        let self_type = tcx.type_of(impl_id).instantiate_identity().skip_norm_wip();
        let definition = self_type.ty_adt_def().into_iter();
        let mut functions = definition
            .flat_map(|definition| tcx.inherent_impls(definition.did()))
            .flat_map(|impl_id| tcx.associated_item_def_ids(*impl_id));
        functions.any(|&other| {
            tcx.item_name(other) == Symbol::intern("try_reserve")
                && tcx.def_kind(other) == DefKind::AssocFn
                && tcx.visibility(other).is_public()
        })
    }

    /// What a script gets from the entries, if Rust can loop over a reference to a value of this type and scripts can hold one.
    pub fn entries(&self, named: &Named) -> Option<Result<Alternatives, String>> {
        let Target::Defined(id) = named.target else {
            return None;
        };
        let id = match self.tcx.def_kind(id) {
            DefKind::Struct | DefKind::Enum | DefKind::Union => id,
            DefKind::TyAlias => {
                let of = self.tcx.type_of(id).instantiate_identity().skip_norm_wip();
                of.ty_adt_def()?.did()
            }
            _ => return None,
        };
        // Several names can be for one type, and only one of them has its functions as methods.
        if self.paths_of_types.get(&id) != Some(&named.path) {
            return None;
        }
        solve(self.tcx, |infcx| {
            Call::new(self, infcx, id, &named.path).entries()
        })?
    }

    /// The parts of a `Result`, or the whole for another type.
    fn value_and_error(&self, output: Ty<'tcx>) -> (Ty<'tcx>, Option<Ty<'tcx>>) {
        match *output.kind() {
            ty::Adt(result, of) if self.tcx.is_diagnostic_item(sym::Result, result.did()) => {
                (of.type_at(0), Some(of.type_at(1)))
            }
            _ => (output, None),
        }
    }

    /// The signature as the crate has it, with type parameters and aliases.
    fn written(&self, id: DefId) -> FnSig<'tcx> {
        let signature = self.tcx.fn_sig(id).instantiate_identity();
        signature.skip_norm_wip().skip_binder()
    }

    /// What a function demands of its types, as the crate has it.
    fn bounds(&self, id: DefId) -> Vec<ty::Clause<'tcx>> {
        let bounds = self.tcx.clauses_of(id).instantiate_identity(self.tcx);
        let bounds = bounds.into_iter();
        bounds.map(|(clause, _)| clause.skip_norm_wip()).collect()
    }

    fn is_known_as(&self, id: DefId, names: &[&str]) -> bool {
        let mut names = names.iter();
        names.any(|name| self.tcx.is_diagnostic_item(Symbol::intern(name), id))
    }

    /// Whether the function does nothing with a value of this type but take it: it demands nothing of the type, and the type is
    /// nowhere else in the signature.
    fn only_takes(&self, id: DefId, of: Ty<'tcx>) -> bool {
        let ty::Param(parameter) = *of.kind() else {
            return false;
        };
        let occurrences_in = |other: Ty<'tcx>| {
            other
                .walk()
                .filter(|part| part.as_type() == Some(of))
                .count()
        };
        let signature = self.written(id);
        // Every type that a script can pass meets these. `std::mem::drop` has the second one, for calls while rustc compiles.
        let is_met_by_all = |clause: &ty::Clause<'tcx>| {
            let bound = clause.as_trait_clause();
            bound.is_some_and(|bound| {
                let is = |item| self.tcx.is_lang_item(bound.def_id(), item);
                is(LangItem::Sized) || is(LangItem::Destruct)
            })
        };
        let mut others = self
            .bounds(id)
            .into_iter()
            .filter(|clause| !is_met_by_all(clause));
        let types = signature.inputs_and_output.iter();
        let occurrences: usize = types.map(occurrences_in).sum();
        parameter.index as usize >= self.tcx.generics_of(id).parent_count
            && occurrences == 1
            && !others.any(|clause| mentions(clause, of))
    }

    /// Whether `luau-vm` calls functions with so many arguments.
    fn supports_arity(&self, arity: usize) -> bool {
        let tcx = self.tcx;
        let numbers = vec![tcx.types.f64; arity];
        let signature = tcx.mk_fn_sig_safe_rust_abi(numbers.iter().copied(), tcx.types.unit);
        let function = Ty::new_fn_ptr(tcx, ty::Binder::dummy(signature));
        let arguments: [GenericArg<'tcx>; 4] = [
            function.into(),
            tcx.lifetimes.re_static.into(),
            Ty::new_tup(tcx, &numbers).into(),
            tcx.types.unit.into(),
        ];
        let implements = solve(tcx, |infcx| {
            infcx.type_implements_trait(self.function, arguments, ty::ParamEnv::empty())
        });
        implements.is_some_and(|answer| answer.must_apply_modulo_regions())
    }
}

/// That of `impl Trait`, or with a letter that Luau does not have, is no name there.
fn name_in_luau(name: Symbol, place: u32) -> String {
    let name = name.as_str();
    if is_luau_name(name) {
        name.to_owned()
    } else {
        format!("T{}", place + 1)
    }
}

/// Whether the type is anywhere in the bound: as what it is about, among what the trait gets, or in a projection.
fn mentions<'tcx>(clause: ty::Clause<'tcx>, of: Ty<'tcx>) -> bool {
    clause.visit_with(&mut Search(of)).is_break()
}

/// Breaks off where it finds this type.
struct Search<'tcx>(Ty<'tcx>);

impl<'tcx> TypeVisitor<TyCtxt<'tcx>> for Search<'tcx> {
    type Result = ControlFlow<()>;

    fn visit_ty(&mut self, of: Ty<'tcx>) -> Self::Result {
        if of == self.0 {
            ControlFlow::Break(())
        } else {
            of.super_visit_with(self)
        }
    }
}

/// All types fit, and still nobody can make the call.
fn refused<'tcx, T>(reason: String) -> Result<T, Stop<'tcx>> {
    Err(Stop::Refused(Stage::Whole, reason))
}

/// More than a script would want, and as many as the arguments that `luau-vm` passes.
const MOST_RESULTS: usize = 8;

/// What a script has for an `Option` of this type. Each of several results can be `nil` then.
///
/// `None` if the first or only result is an `Option` itself or `()`: a script could not tell its `nil` from that for no result.
fn or_nil(of: LuauType) -> Option<LuauType> {
    match of {
        LuauType::Nothing | LuauType::Optional(_) => None,
        LuauType::Several(all) => {
            // A script finds out from the first result whether there is any.
            let mut all = all.into_iter();
            let first = or_nil(all.next()?)?;
            let others = all.map(|one| match one {
                LuauType::Optional(_) => one,
                one => LuauType::Optional(Box::new(one)),
            });
            Some(LuauType::Several(iter::once(first).chain(others).collect()))
        }
        of => Some(LuauType::Optional(Box::new(of))),
    }
}

/// Why no choice of types has fitted so far.
#[derive(Default)]
struct Reasons {
    /// The bounds that do not hold, each for another choice.
    unfit: Vec<String>,
    furthest: Option<(Stage, String)>,
}

impl Reasons {
    fn add_unfit(&mut self, bound: String) {
        if !self.unfit.contains(&bound) {
            self.unfit.push(bound);
        }
    }

    /// Of several choices, the one that comes furthest says most.
    fn add_refused(&mut self, stage: Stage, reason: String) {
        let furthest = self.furthest.as_ref();
        if furthest.is_none_or(|(before, _)| *before < stage) {
            self.furthest = Some((stage, reason));
        }
    }

    fn best(self) -> String {
        if let Some((_, reason)) = self.furthest {
            return reason;
        }
        let bounds: Vec<_> = self
            .unfit
            .iter()
            .map(|bound| format!("`{bound}`"))
            .collect();
        match &bounds[..] {
            [bound] => format!("{bound} does not hold"),
            bounds => format!("none of these holds: {}", bounds.join(", ")),
        }
    }
}

/// Of a struct, enum or union.
struct TypeParameter<'tcx> {
    name: Symbol,
    /// What it is here.
    argument: Ty<'tcx>,
    default: Option<Ty<'tcx>>,
}

/// One attempt to call a function, with types that are chosen for it.
struct Call<'a, 'tcx> {
    calls: &'a Calls<'tcx>,
    tcx: TyCtxt<'tcx>,
    infcx: &'a InferCtxt<'tcx>,
    ocx: ObligationCtxt<'a, 'tcx, FulfillmentError<'tcx>>,
    cause: ObligationCause<'tcx>,
    env: ty::ParamEnv<'tcx>,
    /// How long the texts live that a script passes: for the call, and rustc knows no more about it.
    during: ty::Region<'tcx>,
    id: DefId,
    path: &'a str,
}

impl<'a, 'tcx> Call<'a, 'tcx> {
    fn new(calls: &'a Calls<'tcx>, infcx: &'a InferCtxt<'tcx>, id: DefId, path: &'a str) -> Self {
        let universe = infcx.create_next_universe();
        let during = ty::PlaceholderRegion::new_anon(universe, ty::BoundVar::ZERO);
        Self {
            calls,
            tcx: calls.tcx,
            infcx,
            ocx: ObligationCtxt::new_with_diagnostics(infcx),
            cause: ObligationCause::dummy(),
            env: ty::ParamEnv::empty(),
            during: ty::Region::new_placeholder(calls.tcx, during),
            id,
            path,
        }
    }

    fn bindings(
        self,
        through: Through,
        chosen: &[Choice<'tcx>],
    ) -> Result<Alternatives, Stop<'tcx>> {
        let arguments = self.infcx.fresh_args_for_item(DUMMY_SP, self.id);
        if let Through::Alias(alias) = through {
            self.take_types_of(alias, arguments);
        }
        let signature = self.signature(arguments, chosen)?;
        let written = self.written_with_choices(arguments);
        let is_async = self.tcx.asyncness(self.id).is_async();
        let outputs = if is_async {
            // Nothing in it is left to infer.
            let output = self.output_of_future(signature.output())?;
            [output, output]
        } else {
            [signature.output(), written.output()]
        };
        let [(value, error), (written_value, written_error)] =
            outputs.map(|output| self.calls.value_and_error(output));
        let parameters = self.parameters(signature, written, arguments)?;
        let takes_object = parameters.iter().any(|(_, passed)| {
            matches!(
                passed,
                Passed::Borrowed { .. } | Passed::Copied(_) | Passed::Taken(_)
            )
        });
        if is_async && takes_object {
            // rustc refuses the binding too, but does not say why.
            let reason =
                "it is async, and takes an object, which other tasks could use while it waits";
            return refused(reason.to_owned());
        }
        if value.is_ty_var() || error.is_some_and(|error| error.has_non_region_infer()) {
            self.check_inferred(arguments)?;
        }
        let (result, result_in_source) = self.result(value, written_value)?;
        let room = self.room(signature.inputs(), &parameters, value);
        let native = self.calls.native.as_ref().map(|traits| {
            // First, as nothing else would help. A future that is not `Send` can use what belongs to the thread that has made it,
            // and `neoc` runs it on another one. It is what an `async fn` returns, before anything waits for it.
            if is_async && !self.implements(traits.send, self.natively(traits, signature.output())) {
                let reason = "the future of an `async` function is not `Send`, so it stays on its thread, and a native module runs \
                              it on another";
                return Err(NotNative::needing(Needs::Async, reason));
            }
            // Before the other reasons, which would not help: without `async`, it could give the object. One that takes an object
            // has been refused above, for the bindings too.
            if is_async && result_in_source.has_object() {
                let reason = "a native module cannot give an object from an `async` function: objects stay on the thread of the script, \
                              and the function runs on another";
                return Err(NotNative::needing(Needs::Async, reason));
            }
            let exact = self.native_arguments(traits, signature, written, &parameters)?;
            self.native_result(traits, value, written_value, &result_in_source)?;
            // Last, so that the feature is only named for what it would add.
            if is_async && !traits.has_block_on {
                let reason = "a native module only runs an `async` function with the feature `async` of `neoc-module`";
                return Err(NotNative::needing(Needs::Async, reason));
            }
            Ok(exact)
        });
        let fitting = Fitting {
            function: self.tcx.def_path_hash(self.id),
            path: self.path,
            room,
            native,
            parameters,
            result_in_source,
            result,
            code: error
                .map(|error| self.code(error, written_error))
                .transpose()?,
            fails_silently: error.is_some_and(Ty::is_unit),
            is_generic: self
                .tcx
                .generics_of(self.id)
                .requires_monomorphization(self.tcx),
            is_async,
        };
        let is_in_a_block = self.tcx.is_foreign_item(self.id);
        self.check_whole(arguments)?;
        if is_in_a_block {
            let reason = "a compiled crate does not say whether its `extern` block is hidden";
            return refused(reason.to_owned());
        }
        Ok(fitting.bindings())
    }

    /// Why a native module cannot take the arguments, if it cannot, and otherwise which of them it takes as `Exact`.
    fn native_arguments(
        &self,
        traits: &NativeTraits,
        signature: FnSig<'tcx>,
        written: FnSig<'tcx>,
        parameters: &[(Parameter, Passed)],
    ) -> Result<Vec<bool>, NotNative> {
        let inputs = signature.inputs().iter().zip(written.inputs());
        let objects = self.objects_among(signature.inputs(), parameters);
        let mut exact = Vec::new();
        for (place, ((&input, &written), (_, passed))) in inputs.zip(parameters).enumerate() {
            let refused = |why: &str| {
                let of = self.short(input, written);
                format!("a native module cannot take `{of}`{why}")
            };
            match passed {
                // Any value, such as a table, which only `drop` and the like take.
                Passed::Anything => {}
                // As an `Item` or a `Key`, which `neoc` checks before the call.
                Passed::Chosen {
                    is_optional: false, ..
                } => {}
                Passed::AsItIs(_)
                    if self.implements(traits.argument, self.natively(traits, input)) =>
                {
                    let is_exact = self.must_be_exact(place, input, &objects);
                    exact.push(is_exact);
                    continue;
                }
                Passed::Borrowed { .. } | Passed::Copied(_) | Passed::Taken(_) => {
                    // Not `builtin_deref`, which also leads into a `Box` that the function takes.
                    let held = match *input.kind() {
                        ty::Ref(_, to, _) => to,
                        _ => input,
                    };
                    self.native_object(held).map_err(|why| {
                        NotNative::needing(Needs::Objects, refused(&format!(": {why}")))
                    })?;
                }
                Passed::AsItIs(_) | Passed::Chosen { .. } => {
                    return Err(NotNative::new(refused("")));
                }
            }
            exact.push(false);
        }
        self.native_taken(signature, written, parameters, &exact)?;
        Ok(exact)
    }

    /// The objects among the arguments, by their places. Each has its type already, so Rust's caller cannot choose another for what
    /// depends on it.
    fn objects_among(
        &self,
        inputs: &[Ty<'tcx>],
        parameters: &[(Parameter, Passed)],
    ) -> Vec<(usize, Ty<'tcx>)> {
        let all = inputs.iter().zip(parameters).enumerate();
        let objects = all.filter(|(_, (_, (_, passed)))| {
            matches!(
                passed,
                Passed::Borrowed { .. } | Passed::Copied(_) | Passed::Taken(_)
            )
        });
        let types = objects.map(|(place, (&input, _))| {
            let known = self.infcx.deeply_resolve_ignoring_regions(input);
            (place, self.tcx.erase_and_anonymize_regions(known))
        });
        types.collect()
    }

    /// Whether `neoc` must not convert between a number and a text for the argument at this place: it is one of them, and Rust's
    /// caller could pass the other sort there too, with the same `objects`. An `Option` or a list goes through plain data anyway,
    /// which converts nothing, and `neoc` converts no text to a 64-bit integer.
    fn must_be_exact(&self, place: usize, input: Ty<'tcx>, objects: &[(usize, Ty<'tcx>)]) -> bool {
        let own = self.calls.written(self.id).inputs()[place];
        if self.is_list(input)
            || self.inside_option(input).is_some()
            || self.is_large_integer(input)
            || self.parameters_in(own).is_empty()
        {
            return false;
        }
        let input = self.infcx.deeply_resolve_ignoring_regions(input);
        let mut others = self.other_sort(input).into_iter();
        others.any(|other| self.can_be_called_with(&[&[(place, other)], objects].concat()))
    }

    /// Every type of text if this is a number, and every type of number, also behind a reference, if this is a text. None for what is
    /// neither. These are what Rust's caller could pass, also if scripts never get a signature with one.
    fn other_sort(&self, of: Ty<'tcx>) -> Vec<Ty<'tcx>> {
        let types = &self.tcx.types;
        if matches!(of.kind(), ty::Int(_) | ty::Uint(_) | ty::Float(_)) {
            let lifetime = self.tcx.lifetimes.re_erased;
            let texts = [types.str_, Ty::new_slice(self.tcx, types.u8)];
            let borrowed = texts.map(|text| Ty::new_imm_ref(self.tcx, lifetime, text));
            let owned = texts.into_iter().filter_map(|text| self.owned_type(text));
            borrowed.into_iter().chain(owned).collect()
        } else if self.is_text(of) {
            let numbers = [
                types.f32,
                types.f64,
                types.u8,
                types.u16,
                types.u32,
                types.u64,
                types.u128,
                types.usize,
                types.i8,
                types.i16,
                types.i32,
                types.i64,
                types.i128,
                types.isize,
            ];
            let borrowed =
                numbers.map(|of| Ty::new_imm_ref(self.tcx, self.tcx.lifetimes.re_erased, of));
            numbers.into_iter().chain(borrowed).collect()
        } else {
            Vec::new()
        }
    }

    /// Whether it is a `u64` or an `i64`, which scripts have types of their own for.
    fn is_large_integer(&self, of: Ty<'tcx>) -> bool {
        let types = &self.tcx.types;
        of == types.u64 || of == types.i64
    }

    /// `neoc-module` does not compile a function that takes an object for itself, which an `Anything` can be too, and also
    /// has an argument that it can refuse: the object is gone by then.
    fn native_taken(
        &self,
        signature: FnSig<'tcx>,
        written: FnSig<'tcx>,
        parameters: &[(Parameter, Passed)],
        exact: &[bool],
    ) -> Result<(), NotNative> {
        let inputs = signature.inputs().iter().zip(written.inputs());
        let all: Vec<_> = inputs.zip(parameters).zip(exact).collect();
        let taken = all
            .iter()
            .find(|((_, (_, passed)), _)| matches!(passed, Passed::Taken(_) | Passed::Anything));
        // The values that the library checks itself. `neoc` checks an `Option` of a 64-bit integer, items and objects.
        let refusable = all.iter().find(|&&(((&of, _), (_, passed)), &is_exact)| {
            if !matches!(passed, Passed::AsItIs(_)) {
                return false;
            }
            let is_left_out = self
                .inside_option(of)
                .is_some_and(|inside| !self.is_large_integer(inside));
            is_exact || self.is_list(of) || is_left_out
        });
        let (Some(&(((&taken, &of_taken), _), _)), Some(&(((&other, &of_other), _), _))) =
            (taken, refusable)
        else {
            return Ok(());
        };
        let (taken, other) = (self.short(taken, of_taken), self.short(other, of_other));
        let reason = format!(
            "a native module cannot take `{taken}` for itself beside `{other}`: a wrong value there would destroy the object"
        );
        Err(NotNative::needing(Needs::Objects, reason))
    }

    /// Why a native module cannot have values of this held type as objects.
    fn native_object(&self, of: Ty<'tcx>) -> Result<(), &'static str> {
        let held = self.held_type(of).expect("only a held type is an object");
        if !held.hidden_on.is_empty() {
            Err("the crate has no public name for the type")
        } else {
            Ok(())
        }
    }

    /// Why a native module cannot return what the function gives, if it cannot.
    fn native_result(
        &self,
        traits: &NativeTraits,
        value: Ty<'tcx>,
        written: Ty<'tcx>,
        returns: &Returns,
    ) -> Result<(), NotNative> {
        let refused = |why: &str| {
            let of = self.short(value, written);
            format!("a native module cannot return `{of}`{why}")
        };
        // Also one that can be missing: rustc finds out whether `neoc-module` returns it.
        if let Some(held) = self.object_in(value, returns) {
            return self
                .native_object(held)
                .map_err(|why| NotNative::needing(Needs::Objects, refused(&format!(": {why}"))));
        }
        self.native_objects(value, returns)
            .map_err(|why| NotNative::needing(Needs::Objects, refused(&format!(": {why}"))))?;
        if returns.ends_with_optional_pair() {
            let reason = refused(
                ": an `Option` of a pair inside another pair gives one `nil` in place of two results, which a native module cannot say",
            );
            return Err(NotNative::needing(Needs::SeveralResults, reason));
        }
        let given = self.native_type(value, returns);
        let given = given.map(|given| self.natively(traits, given));
        if given.is_some_and(|given| self.implements(traits.value, given)) {
            return Ok(());
        }
        Err(NotNative::new(refused("")))
    }

    /// As [`Self::native_object`], for each object that is in the value, also one of several results.
    fn native_objects(&self, value: Ty<'tcx>, returns: &Returns) -> Result<(), &'static str> {
        match returns {
            Returns::Object(_) => self.native_object(value),
            Returns::Borrowed(inside) => value
                .builtin_deref(true)
                .map_or(Ok(()), |value| self.native_objects(value, inside)),
            Returns::Optional(inside) => self
                .inside_option(value)
                .map_or(Ok(()), |value| self.native_objects(value, inside)),
            Returns::Pair(both) => {
                let ty::Tuple(values) = *value.kind() else {
                    return Ok(());
                };
                let mut all = values.iter().zip(&**both);
                all.try_for_each(|(value, returns)| self.native_objects(value, returns))
            }
            Returns::Never
            | Returns::Text
            | Returns::SharedText
            | Returns::Item
            | Returns::AsItIs(_) => Ok(()),
        }
    }

    /// The type of the value, if the result is one object or an `Option` of one: itself, or a clone of what a reference leads to.
    fn object_in(&self, value: Ty<'tcx>, returns: &Returns) -> Option<Ty<'tcx>> {
        match returns {
            Returns::Object(_) => Some(value),
            Returns::Borrowed(inside) => self.object_in(value.builtin_deref(true)?, inside),
            Returns::Optional(inside) => self.object_in(self.inside_option(value)?, inside),
            _ => None,
        }
    }

    /// The type that a binding for a native module returns for this value, to ask rustc whether `neoc-module` returns it.
    fn native_type(&self, value: Ty<'tcx>, returns: &Returns) -> Option<Ty<'tcx>> {
        match returns {
            Returns::Never => Some(self.tcx.types.unit),
            Returns::Text => self.owned_type(value.builtin_deref(true)?),
            Returns::SharedText => self.owned_type(self.in_shared_text(value)?),
            Returns::AsItIs(_) | Returns::Item => Some(value),
            Returns::Borrowed(inside) => self.native_type(value.builtin_deref(true)?, inside),
            Returns::Optional(inside) => {
                let inside = self.native_type(self.inside_option(value)?, inside)?;
                Some(Ty::new_option(self.tcx, inside))
            }
            Returns::Pair(both) => {
                let ty::Tuple(values) = *value.kind() else {
                    return None;
                };
                let mut all = Vec::new();
                for (value, returns) in values.iter().zip(&**both) {
                    let given = self.native_type(value, returns)?;
                    match *given.kind() {
                        // The values of a pair inside are results like the others.
                        ty::Tuple(inside) if returns.is_pair() => all.extend(inside),
                        _ => all.push(given),
                    }
                }
                Some(Ty::new_tup(self.tcx, &all))
            }
            // The type of an object is one of the library's own, which does not exist here. `f64` stands in for it: both can be
            // one of several results. [`Self::native_objects`] has checked the object itself.
            Returns::Object(_) => Some(self.tcx.types.f64),
        }
    }

    /// The type as the source for a native module has it, with `neoc-module`'s `Item` in place of that of `luau-vm`. Both have the
    /// same order, equality and hash, but only that of `neoc-module` is `Send` and `Sync`.
    fn natively(&self, traits: &NativeTraits, of: Ty<'tcx>) -> Ty<'tcx> {
        let Some(item) = traits.item else {
            return of;
        };
        let item = Ty::new_adt(self.tcx, self.tcx.adt_def(item), ty::List::empty());
        of.fold_with(&mut BottomUpFolder {
            tcx: self.tcx,
            ty_op: |part| if part == self.calls.item { item } else { part },
            lt_op: |lifetime| lifetime,
            ct_op: |constant| constant,
        })
    }

    /// What `ToOwned` makes of a borrowed value of this type.
    fn owned_type(&self, of: Ty<'tcx>) -> Option<Ty<'tcx>> {
        let to_owned = self.tcx.get_diagnostic_item(Symbol::intern("ToOwned"))?;
        let mut inside = self.tcx.associated_item_def_ids(to_owned).iter();
        let owned = inside.find(|&&id| self.tcx.item_name(id).as_str() == "Owned")?;
        let owned = Ty::new_projection(self.tcx, ty::IsRigid::No, *owned, [of]);
        let owned = ty::Unnormalized::new_wip(owned);
        let owned = self.ocx.normalize(&self.cause, self.env, owned);
        self.check_no_errors(self.ocx.try_evaluate_obligations())
            .ok()?;
        Some(self.infcx.deeply_resolve_ignoring_regions(owned))
    }

    /// With the chosen types, if they fit the bounds.
    fn signature(
        &self,
        arguments: GenericArgsRef<'tcx>,
        chosen: &[Choice<'tcx>],
    ) -> Result<FnSig<'tcx>, Stop<'tcx>> {
        // Before the types of the signature: rustc reports a problem once, and a bound says more about it.
        self.register_bounds(arguments);
        let signature = self.instantiated(arguments);
        self.check_no_errors(self.ocx.try_evaluate_obligations())?;
        self.choose_for_containers(signature);
        self.choose(signature, chosen)?;
        Ok(self.infcx.deeply_resolve_ignoring_regions(signature))
    }

    /// What an `async fn` gives in the end. To rustc it returns some future.
    fn output_of_future(&self, future: Ty<'tcx>) -> Result<Ty<'tcx>, Stop<'tcx>> {
        let output = self.tcx.require_lang_item(LangItem::FutureOutput, DUMMY_SP);
        let output = Ty::new_projection(self.tcx, ty::IsRigid::No, output, [future]);
        let output = self
            .ocx
            .normalize(&self.cause, self.env, ty::Unnormalized::new_wip(output));
        self.check_no_errors(self.ocx.try_evaluate_obligations())?;
        Ok(self.infcx.deeply_resolve_ignoring_regions(output))
    }

    /// The type that the function is in, or that it makes as a variant, is the one of the alias.
    fn take_types_of(&self, alias: DefId, arguments: GenericArgsRef<'tcx>) {
        let of_alias = self.infcx.fresh_args_for_item(DUMMY_SP, alias);
        let mut own = self.tcx.parent(self.id);
        if self.tcx.def_kind(own) == DefKind::Variant {
            own = self.tcx.parent(own);
        }
        let types = [(own, arguments), (alias, of_alias)];
        let [own, alias] = types.map(|(id, arguments)| {
            let of = self.tcx.type_of(id).instantiate(self.tcx, arguments);
            self.ocx.normalize(&self.cause, self.env, of)
        });
        // `names` only lists what is there for the alias, so they are equal.
        let _ = self.ocx.eq(&self.cause, self.env, own, alias);
    }

    /// Where Rust lets the caller choose the type of an argument, a script has numbers and texts. So
    /// we decide to try `f64` and `&str`. For the `T` of a `Vec<T>` these are `&str`, for a table of texts, and `Item`, for a `Vec`
    /// that the script holds.
    ///
    /// Each attempt makes the choices of the one before it again, and ends at the next argument without one.
    fn choose(&self, signature: FnSig<'tcx>, chosen: &[Choice<'tcx>]) -> Result<(), Stop<'tcx>> {
        let mut chosen = chosen.iter();
        let written = self.calls.written(self.id);
        for (&input, &written) in signature.inputs().iter().zip(written.inputs()) {
            // Each choice can tell rustc other types, and what it knows is not ours to choose.
            self.check_no_errors(self.ocx.try_evaluate_obligations())?;
            let Some((open, mut choices)) = self.open_type(input) else {
                continue;
            };
            if self.calls.only_takes(self.id, written) {
                choices = vec![self.anything()];
            }
            match chosen.next() {
                None => return Err(Stop::Open(choices)),
                Some(Choice::LeftToOthers) => {}
                Some(&Choice::Type(of)) => {
                    let _ = self.ocx.eq(&self.cause, self.env, open, of);
                }
            }
        }
        self.check_no_errors(self.ocx.try_evaluate_obligations())?;
        let mut inputs = signature.inputs().iter();
        if inputs.any(|&input| self.open_type(input).is_some()) {
            return Err(Stop::StillOpen);
        }
        Ok(())
    }

    /// A value that scripts hold can have been made for any type, and nobody knows it when the bindings are compiled. So one
    /// type stands for all: `luau-vm`'s `Item`. A parameter with a default gets that, such as the hasher of a `HashMap`.
    fn choose_for_containers(&self, signature: FnSig<'tcx>) {
        let resolved = |of| self.infcx.deeply_resolve_ignoring_regions(of);
        // For a `Vec<T>` that the function takes, a script passes a table or a `Vec` that it holds, and `choose` tries both.
        let list_taken = |of| {
            let of = resolved(of);
            let of = self.inside_option(of).unwrap_or(of);
            self.is_list(of).then_some(of)
        };
        let inputs = signature.inputs().iter().map(|&of| (of, list_taken(of)));
        let (value, _) = self.calls.value_and_error(signature.output());
        for (of, list) in inputs.chain([(value, None)]) {
            for part in resolved(of).walk().filter_map(GenericArg::as_type) {
                for parameter in self.parameters_of(part).into_iter().flatten() {
                    if parameter.default.is_none() && Some(part) == list {
                        continue;
                    }
                    if self.infcx.shallow_resolve(parameter.argument).is_ty_var() {
                        let choice = parameter.default.unwrap_or(self.calls.item);
                        let _ = self
                            .ocx
                            .eq(&self.cause, self.env, parameter.argument, choice);
                    }
                }
            }
        }
    }

    /// The type parameters of a type that scripts could hold: a struct, enum or union without lifetime or const parameters. Scripts have
    /// something of their own for texts, `Option` and `Result`, and for what `luau-vm` both takes and gives, such as `Item`.
    fn parameters_of(&self, of: Ty<'tcx>) -> Option<Vec<TypeParameter<'tcx>>> {
        let ty::Adt(definition, arguments) = *of.kind() else {
            return None;
        };
        let id = definition.did();
        let is_of_luau_vm = || {
            Some(id.krate) == self.calls.item.ty_adt_def().map(|item| item.did().krate)
                && self.implements(self.calls.argument, of)
                && self.implements(self.calls.value, of)
        };
        if self.is_owned_text(of)
            || self.calls.is_known_as(id, &["Option", "Result"])
            || self.is_anything(of)
            || is_of_luau_vm()
        {
            return None;
        }
        let parameters = self.tcx.generics_of(id).own_params.iter().zip(arguments);
        let parameters = parameters.map(|(parameter, argument)| {
            let default = parameter.default_value(self.tcx);
            let default = default.map(|default| {
                let default = default.instantiate(self.tcx, arguments);
                self.ocx.normalize(&self.cause, self.env, default)
            });
            Some(TypeParameter {
                name: parameter.name,
                argument: argument.as_type()?,
                default: default.and_then(GenericArg::as_type),
            })
        });
        parameters.collect()
    }

    fn anything(&self) -> Ty<'tcx> {
        let during = self.tcx.mk_args(&[self.during.into()]);
        Ty::new_adt(self.tcx, self.calls.anything, during)
    }

    fn is_anything(&self, of: Ty<'tcx>) -> bool {
        of.ty_adt_def() == Some(self.calls.anything)
    }

    /// Whether a part of the type stands for what a script chooses.
    fn has_choice(&self, of: Ty<'tcx>) -> bool {
        let mut parts = of.walk().filter_map(GenericArg::as_type);
        parts.any(|part| part == self.calls.item || self.is_anything(part))
    }

    /// The signature with the names of the type parameters that rustc does not know, or that are what the script chooses, and what
    /// rustc knows for the others, such as `Option<Item>`.
    fn written_with_choices(&self, arguments: GenericArgsRef<'tcx>) -> FnSig<'tcx> {
        let arguments = self.infcx.deeply_resolve_ignoring_regions(arguments);
        let own = ty::GenericArgs::identity_for_item(self.tcx, self.id);
        let arguments = own
            .iter()
            .zip(arguments)
            .map(|(own, argument)| match argument.as_type() {
                Some(of)
                    if !of.has_non_region_infer()
                        && of != self.calls.item
                        && !self.is_anything(of) =>
                {
                    argument
                }
                _ => own,
            });
        let signature = self.tcx.fn_sig(self.id);
        let signature = signature.instantiate(self.tcx, self.tcx.mk_args_from_iter(arguments));
        signature.skip_norm_wip().skip_binder()
    }

    /// The type of an argument that rustc does not know yet, and what a script has for it.
    fn open_type(&self, input: Ty<'tcx>) -> Option<(Ty<'tcx>, Vec<Ty<'tcx>>)> {
        let types = &self.tcx.types;
        let input = self.infcx.shallow_resolve(input);
        let text = || Ty::new_imm_ref(self.tcx, self.during, types.str_);
        if input.is_ty_var() {
            return Some((input, vec![types.f64, text()]));
        }
        match *input.kind() {
            ty::Ref(_, to, Mutability::Not) => {
                let to = self.infcx.shallow_resolve(to);
                to.is_ty_var().then(|| (to, vec![types.str_]))
            }
            _ if let Some(inside) = self.inside_option(input) => self.open_type(inside),
            ty::Adt(_, inside) if self.is_list(input) => {
                let element = self.infcx.shallow_resolve(inside.type_at(0));
                if element.is_ty_var() {
                    // `luau-vm` takes no `Vec` of numbers.
                    Some((element, vec![text(), self.calls.item]))
                } else {
                    self.open_type(element)
                }
            }
            _ => None,
        }
    }

    /// rustc reports a problem once. So what follows from a bound, such as `F::Output: ToString`, comes after
    /// it, wherever the function has it.
    fn instantiated(&self, arguments: GenericArgsRef<'tcx>) -> FnSig<'tcx> {
        let signature = self
            .tcx
            .fn_sig(self.id)
            .instantiate(self.tcx, arguments)
            .skip_norm_wip();
        let signature = self
            .infcx
            .instantiate_binder_with_fresh_vars(DUMMY_SP, FnCall, signature);
        self.ocx
            .normalize(&self.cause, self.env, ty::Unnormalized::new_wip(signature))
    }

    fn register_bounds(&self, arguments: GenericArgsRef<'tcx>) {
        let bounds = self.tcx.clauses_of(self.id);
        let bounds = bounds.instantiate(self.tcx, arguments).into_iter();
        let mut bounds: Vec<_> = bounds.map(|(clause, _)| clause).collect();
        bounds.sort_by_key(|clause| clause.skip_norm_wip().has_aliases());
        for clause in bounds {
            let clause = self.ocx.normalize(&self.cause, self.env, clause);
            let cause = self.cause.clone();
            self.ocx
                .register_obligation(Obligation::new(self.tcx, cause, self.env, clause));
        }
    }

    fn check_no_errors(
        &self,
        errors: TraitErrors<FulfillmentError<'tcx>>,
    ) -> Result<(), Stop<'tcx>> {
        // That a type lacks a trait says more than that it also lacks something of the trait.
        let is_not_a_trait_bound = |error: &FulfillmentError<'tcx>| {
            error.root_obligation.predicate.as_trait_clause().is_none()
        };
        match errors.into_iter().min_by_key(is_not_a_trait_bound) {
            Some(error) => {
                let bound = error.root_obligation.predicate;
                let bound = self.infcx.deeply_resolve_ignoring_regions(bound);
                let bound = self.tcx.erase_and_anonymize_regions(bound);
                Err(Stop::Unfit(short(self.tcx, bound)))
            }
            None => Ok(()),
        }
    }

    /// Of the type `self.id`, which is no function.
    fn entries(&self) -> Option<Result<Alternatives, String>> {
        let tcx = self.tcx;
        let written = tcx.type_of(self.id).instantiate_identity().skip_norm_wip();
        let ty::Adt(_, parameters) = *written.kind() else {
            return None;
        };
        if !parameters
            .iter()
            .all(|parameter| parameter.as_type().is_some())
        {
            return None;
        }
        let with_defaults = |choose: &dyn Fn(&ty::GenericParamDef) -> ty::GenericArg<'tcx>| {
            ty::GenericArgs::for_item(tcx, self.id, |parameter, before| {
                let default = parameter.default_value(tcx);
                let default = default.map(|of| of.instantiate(tcx, before).skip_norm_wip());
                default.unwrap_or_else(|| choose(parameter))
            })
        };
        let arguments = with_defaults(&|_| self.calls.item.into());
        // In Luau the type only has the parameters without a default.
        let written_arguments = with_defaults(&|parameter| tcx.mk_param_from_def(parameter));
        let value = tcx.type_of(self.id).instantiate(tcx, arguments);
        // A default can be a type that rustc has to look up first.
        let value = self.ocx.normalize(&self.cause, self.env, value);
        let errors = self.ocx.try_evaluate_obligations();
        self.check_no_errors(errors).ok()?;
        let value = self.infcx.deeply_resolve_ignoring_regions(value);
        let of = self.held_type(value)?;
        let entry = self.entry_of(value, self.env)?;
        let written = tcx.type_of(self.id).instantiate(tcx, written_arguments);
        let written = written.skip_norm_wip();
        let env = self.env_of_loop(value, written);
        let written = self.entry_of(written, env).unwrap_or(entry);
        let refused = |problem: &str| {
            let entry = self.short(entry, written);
            Some(Err(format!("each entry would be `{entry}`, {problem}")))
        };
        if self.has_too_many_results(entry) {
            return refused(&format!("so more than {MOST_RESULTS} results"));
        }
        let Some((luau, returns)) = self.given(entry, written) else {
            return refused("which a script cannot have");
        };
        if luau.can_start_with_nil() {
            return refused("and Luau ends a loop at the first `nil`");
        }
        let host = Host::native(names_in(self.path).next().unwrap_or_default());
        let native = self
            .calls
            .native
            .is_some()
            .then(|| self.native_entries(value, entry, &returns, host));
        Some(Ok(Alternatives {
            function: None,
            loops_over: Some(host.held(&of.in_source(host))),
            best: Binding {
                is_async: false,
                parameters: Vec::new(),
                result: self.in_both_languages(entry, written, luau),
                error: None,
                source: returns.for_entries_of(&of),
                native,
            },
            otherwise: Vec::new(),
        }))
    }

    /// The source of what a native module makes of each entry of a loop over `value`, or why it cannot have the loop.
    fn native_entries(
        &self,
        value: Ty<'tcx>,
        entry: Ty<'tcx>,
        returns: &Returns,
        host: Host,
    ) -> Result<String, NotNative> {
        self.native_object(value)
            .map_err(|why| NotNative::needing(Needs::Objects, why))?;
        // As for results of functions.
        if returns.has_object_in_pair() {
            let reason = "a native module cannot give an object as one of several results";
            return Err(NotNative::needing(Needs::Objects, reason));
        }
        if returns.is_nested_pair() {
            let reason =
                "a native module can only give single values for each entry, not a pair of them";
            return Err(NotNative::needing(Needs::SeveralResults, reason));
        }
        if let Some(held) = self.object_in(entry, returns) {
            self.native_object(held).map_err(|why| {
                let of = self.short(entry, entry);
                let reason = format!("a native module cannot give `{of}`: {why}");
                NotNative::needing(Needs::Objects, reason)
            })?;
        }
        Ok(returns.converter(host))
    }

    /// The bounds of the type `written`, and those that its loop demands besides, such as `T: Clone`. `value` is the type with what a
    /// script chooses, for which rustc knows the impl of the loop.
    fn env_of_loop(&self, value: Ty<'tcx>, written: Ty<'tcx>) -> ty::ParamEnv<'tcx> {
        let tcx = self.tcx;
        let env = tcx.param_env(self.id);
        let Some(impl_id) = self.impl_of_loop(value) else {
            return env;
        };
        let arguments = self.infcx.fresh_args_for_item(DUMMY_SP, impl_id);
        let in_impl = tcx.impl_trait_ref(impl_id).instantiate(tcx, arguments);
        let in_impl = in_impl.skip_norm_wip().self_ty();
        let borrowed = Ty::new_imm_ref(tcx, self.during, written);
        if self.ocx.eq(&self.cause, env, in_impl, borrowed).is_err() {
            return env;
        }
        let bounds = tcx.clauses_of(impl_id).instantiate(tcx, arguments);
        for (bound, _) in bounds {
            let bound = self.ocx.normalize(&self.cause, env, bound);
            let obligation = Obligation::new(tcx, self.cause.clone(), env, bound);
            self.ocx.register_obligation(obligation);
        }
        let errors = self.ocx.try_evaluate_obligations().into_iter();
        let missing = errors.filter_map(|error| error.obligation.predicate.as_clause());
        ty::ParamEnv::new(tcx, env.caller_bounds().chain(elaborate(tcx, missing)))
    }

    /// The impl of `IntoIterator` for a reference to such a value.
    fn impl_of_loop(&self, value: Ty<'tcx>) -> Option<DefId> {
        let into_iterator = self.tcx.get_diagnostic_item(sym::IntoIterator)?;
        let borrowed = Ty::new_imm_ref(self.tcx, self.during, value);
        let trait_ref = ty::TraitRef::new(self.tcx, into_iterator, [borrowed]);
        let obligation = Obligation::new(self.tcx, self.cause.clone(), self.env, trait_ref);
        match SelectionContext::new(self.infcx).select(&obligation) {
            Ok(Some(ImplSource::UserDefined(found))) => Some(found.impl_def_id),
            _ => None,
        }
    }

    /// What Rust's iterator over a reference to such a value gives, if there is one.
    fn entry_of(&self, value: Ty<'tcx>, env: ty::ParamEnv<'tcx>) -> Option<Ty<'tcx>> {
        let into_iterator = self.tcx.get_diagnostic_item(sym::IntoIterator)?;
        let borrowed = Ty::new_imm_ref(self.tcx, self.during, value);
        let can_loop = self
            .infcx
            .type_implements_trait(into_iterator, [borrowed], env);
        if !can_loop.must_apply_modulo_regions() {
            return None;
        }
        let mut inside = self.tcx.associated_item_def_ids(into_iterator).iter();
        let item = inside.find(|&&id| self.tcx.item_name(id) == sym::Item)?;
        let entry = Ty::new_projection(self.tcx, ty::IsRigid::No, *item, [borrowed]);
        let entry = ty::Unnormalized::new_wip(entry);
        let entry = self.ocx.normalize(&self.cause, env, entry);
        let errors = self.ocx.try_evaluate_obligations();
        self.check_no_errors(errors).ok()?;
        Some(self.infcx.deeply_resolve_ignoring_regions(entry))
    }

    fn parameters(
        &self,
        signature: FnSig<'tcx>,
        written: FnSig<'tcx>,
        arguments: GenericArgsRef<'tcx>,
    ) -> Result<Vec<(Parameter, Passed)>, Stop<'tcx>> {
        // A default such as the one of `S = Option<T>` hides in `written` that the function has bounds for `S`.
        let own = self.calls.written(self.id).inputs();
        let inputs = signature.inputs().iter().zip(written.inputs()).zip(own);
        // `zip` stops at the shorter one, so that each input needs a name or `None`.
        let names = self.parameter_names().iter().copied();
        inputs
            .zip(names.chain(iter::repeat(None)))
            .map(|(((&input, &written), &own), name)| {
                // rustc checks later whether the function is content with a text that lives so long.
                let during_call = self.during_call(input);
                let passed = self.passed(input, own, arguments);
                if let Some(passed) = passed
                    && let Some(luau) = self.luau_type(input, written)
                    && self
                        .ocx
                        .sub(&self.cause, self.env, during_call, input)
                        .is_ok()
                {
                    let name = name.filter(|name| name.name != kw::Underscore);
                    let name = name.map(|name| name.as_str().to_owned());
                    let of = self.in_both_languages(input, written, luau);
                    return Ok((Parameter { name, of }, passed));
                }
                let reason = format!("it takes `{}`", self.short(input, written));
                Err(Stop::Refused(Stage::Arguments, reason))
            })
            .collect()
    }

    /// The type with each reference in it for the time of the call. What is inside a value that a script holds stays as it is.
    fn during_call(&self, input: Ty<'tcx>) -> Ty<'tcx> {
        match *input.kind() {
            _ if self.held_type(input).is_some() => input,
            ty::Ref(_, to, mutability) if self.held_type(to).is_some() => {
                Ty::new_ref(self.tcx, self.during, to, mutability)
            }
            _ => ty::fold_regions(self.tcx, input, |_, _| self.during),
        }
    }

    /// What memory the function can need for the values that a script chooses, where Rust would end the program without it.
    fn room(
        &self,
        inputs: &[Ty<'tcx>],
        parameters: &[(Parameter, Passed)],
        value: Ty<'tcx>,
    ) -> Option<Room> {
        self.room_in_container(inputs, value).or_else(|| {
            let is_kept = |(_, passed): &(Parameter, Passed)| {
                matches!(
                    passed,
                    Passed::Chosen {
                        is_borrowed: false,
                        ..
                    }
                )
            };
            (self.may_be_new(value) || parameters.iter().any(is_kept)).then_some(Room::Parts)
        })
    }

    /// Whether the function may have made a value of Rust with what a script chooses in it. What it only takes out of a container is not
    /// new, such as the key and the value that `BTreeMap::pop_first` gives.
    fn may_be_new(&self, result: Ty<'tcx>) -> bool {
        match *result.kind() {
            _ if self.is_choice(result) => false,
            ty::Ref(..) => false,
            ty::Tuple(parts) => parts.iter().any(|part| self.may_be_new(part)),
            _ => match self.inside_option(result) {
                Some(inside) => self.may_be_new(inside),
                None => self.has_choice(result),
            },
        }
    }

    /// The same for a function of Rust itself that changes one of its containers, which can say how much it needs. What a function of
    /// another crate does is not known, and more room in the container could change that.
    fn room_in_container(&self, inputs: &[Ty<'tcx>], value: Ty<'tcx>) -> Option<Room> {
        if !self.comes_with_rustc(self.id.krate) {
            return None;
        }
        let (&first, others) = inputs.split_first()?;
        let ty::Ref(_, container, Mutability::Mut) = *first.kind() else {
            return None;
        };
        if self.held_type(container).is_none() || !self.implements(self.calls.container, container)
        {
            return None;
        }
        let is_same = |other: &Ty<'tcx>| matches!(*other.kind(), ty::Ref(_, to, Mutability::Mut) if to == container);
        let is_number = |other: &Ty<'tcx>| *other == self.tcx.types.usize;
        let number = others.iter().position(is_number).map(|place| place + 1);
        let name = self.tcx.opt_item_name(self.id);
        let is_named = |start| name.is_some_and(|name| name.as_str().starts_with(start));
        if let Some(other) = others.iter().position(is_same) {
            Some(Room::Append(other + 1))
        } else if value == container {
            // What the number means is only known of this one.
            Some(Room::Split(number.filter(|_| is_named("split_off"))))
        } else if is_named("shrink_to") {
            Some(Room::Shrink(number))
        } else {
            others.contains(&self.calls.item).then_some(Room::One)
        }
    }

    /// How the parameter of a closure names a held type. Without a public path, as for one of a crate that this crate only uses
    /// itself, rustc still finds it out from the function.
    fn held_in_source(&self, held: Ty<'tcx>) -> Option<InSource> {
        let of = self.held_type(held)?;
        let has_parameters = held.walk().nth(1).is_some();
        let is_named = of.hidden_on.is_empty() || has_parameters;
        Some(InSource(is_named.then_some(of)))
    }

    /// `None` if `luau-vm` does not have this type for a function.
    fn passed(
        &self,
        input: Ty<'tcx>,
        own: Ty<'tcx>,
        arguments: GenericArgsRef<'tcx>,
    ) -> Option<Passed> {
        if self.is_anything(input) {
            return Some(Passed::Anything);
        }
        let optional = self.inside_option(input);
        let choice = optional.unwrap_or(input);
        if self.is_choice(choice) {
            return Some(Passed::Chosen {
                needs_key: self.orders_or_hashes(own, arguments),
                is_borrowed: choice.is_ref(),
                is_optional: optional.is_some(),
            });
        }
        if let Some(of) = self.held_in_source(input) {
            let is_copied = self.infcx.type_is_copy_modulo_regions(self.env, input);
            return Some(if is_copied {
                Passed::Copied(of)
            } else {
                Passed::Taken(of)
            });
        }
        if !self.implements(self.calls.argument, input) {
            return None;
        }
        Some(match *input.kind() {
            ty::Ref(_, to, mutability) if let Some(of) = self.held_in_source(to) => {
                Passed::Borrowed {
                    of,
                    is_mutable: mutability.is_mut(),
                }
            }
            _ => Passed::AsItIs(in_source(self.tcx.erase_and_anonymize_regions(input))),
        })
    }

    /// Whether the script chooses it: an `Item` or a `&Item`.
    fn is_choice(&self, of: Ty<'tcx>) -> bool {
        match *of.kind() {
            ty::Ref(_, to, Mutability::Not) => to == self.calls.item,
            _ => of == self.calls.item,
        }
    }

    /// Whether the function orders or hashes what this argument has of a type parameter. To find out, this asks rustc whether the
    /// function could also be called with a type there that has neither.
    fn orders_or_hashes(&self, own: Ty<'tcx>, arguments: GenericArgsRef<'tcx>) -> bool {
        let mut parameters = self.parameters_in(own).into_iter();
        parameters.any(|parameter| self.needs_order_or_hash(parameter, arguments))
    }

    /// The type parameters that a type of the signature has, by their places.
    fn parameters_in(&self, own: Ty<'tcx>) -> Vec<u32> {
        // As in `<Map<K, V> as Entry>::Value`, which can be `V`.
        let env = TypingEnv::non_body_analysis(self.tcx, self.id);
        let resolved = ty::Unnormalized::new_wip(own);
        let resolved = self.tcx.try_normalize_erasing_regions(env, resolved);
        let parts = resolved.unwrap_or(own).walk();
        let parameters = parts.filter_map(|part| match part.as_type().map(Ty::kind) {
            Some(ty::Param(parameter)) => Some(parameter.index),
            _ => None,
        });
        parameters.collect()
    }

    fn needs_order_or_hash(&self, parameter: u32, arguments: GenericArgsRef<'tcx>) -> bool {
        let arguments = self.infcx.deeply_resolve_ignoring_regions(arguments);
        let arguments = self.tcx.erase_and_anonymize_regions(arguments);
        let is_needed = solve(self.tcx, |infcx| {
            let call = Call::new(self.calls, infcx, self.id, self.path);
            let open = infcx.fresh_args_for_item(DUMMY_SP, self.id);
            let arguments = arguments.iter().zip(open).enumerate();
            let arguments = arguments.map(|(place, (known, open))| {
                if place == parameter as usize {
                    self.calls.without_order.into()
                } else if known.has_infer() {
                    open
                } else {
                    known
                }
            });
            call.register_bounds(self.tcx.mk_args_from_iter(arguments));
            let errors = call.ocx.try_evaluate_obligations();
            errors.into_iter().any(|error| {
                let bound = error.obligation.predicate.as_trait_clause();
                bound.is_some_and(|bound| {
                    let names = ["Ord", "PartialOrd", "Hash"];
                    self.calls.is_known_as(bound.def_id(), &names)
                })
            })
        });
        // If rustc gives up, NaN is an error rather than a wrong place in a map.
        is_needed.unwrap_or(true)
    }

    /// Whether Rust's caller can pass values of these types at these places. rustc infers the type parameters from them alone, as they
    /// can all differ from what was chosen for scripts. A bound that it cannot decide holds.
    fn can_be_called_with(&self, passed: &[(usize, Ty<'tcx>)]) -> bool {
        let can_be = solve(self.tcx, |infcx| {
            let call = Call::new(self.calls, infcx, self.id, self.path);
            let arguments = infcx.fresh_args_for_item(DUMMY_SP, self.id);
            call.register_bounds(arguments);
            let signature = call.instantiated(arguments);
            let takes_all = passed.iter().all(|&(place, of)| {
                let of = ty::fold_regions(call.tcx, of, |_, _| call.during);
                let input = signature.inputs()[place];
                call.ocx.eq(&call.cause, call.env, of, input).is_ok()
            });
            let errors = call.ocx.try_evaluate_obligations();
            takes_all && errors.into_iter().next().is_none()
        });
        // If rustc gives up, a script rather gets an error than a value that was converted.
        can_be.unwrap_or(true)
    }

    /// `None` for a type whose values scripts cannot hold: a type parameter without a default can only be what the script
    /// chooses. A type with parameters also needs a path, since rustc often cannot find out what they are. Rust's own ones have one
    /// everywhere, whether this crate passes them on or not.
    fn held_type(&self, of: Ty<'tcx>) -> Option<HeldType> {
        let parameters = self.parameters_of(of)?;
        let mut names = Vec::new();
        for (place, parameter) in (0..).zip(&parameters) {
            if parameter.argument != parameter.default.unwrap_or(self.calls.item) {
                return None;
            }
            if parameter.default.is_none() {
                names.push(name_in_luau(parameter.name, place));
            }
        }
        let id = of.ty_adt_def()?.did();
        let path = self.calls.paths_of_types.get(&id).cloned();
        if path.is_none() && !parameters.is_empty() && !self.comes_with_rustc(id.krate) {
            return None;
        }
        let on = Systems::from([self.calls.system.clone()]);
        Some(HeldType {
            parameters: names,
            copied_on: if self.is_copied(of) {
                on.clone()
            } else {
                Systems::new()
            },
            hidden_on: if path.is_none() {
                on.clone()
            } else {
                Systems::new()
            },
            path: path.unwrap_or_else(|| with_no_trimmed_paths!(self.tcx.def_path_str(id))),
            definitions: BTreeMap::from([(self.definition(id), on)]),
        })
    }

    fn comes_with_rustc(&self, krate: CrateNum) -> bool {
        let folder = &self.tcx.sess.target_tlib_path.dir;
        let source = self.tcx.used_crate_source(krate);
        source.paths().any(|path| path.starts_with(folder))
    }

    fn definition(&self, id: DefId) -> Definition {
        let crate_name = self.tcx.crate_name(id.krate);
        let others = self.tcx.crates(()).iter();
        let mut others = others.filter(|other| **other != id.krate);
        // What std uses for itself, such as its `hashbrown`, is no other version to anybody else.
        let has_other_version = others.any(|other| {
            self.tcx.crate_name(*other) == crate_name && !self.comes_with_rustc(*other)
        });
        Definition {
            crate_name: crate_name.to_string(),
            // It depends on how the crate was built, so without a need, no file has it.
            crate_id: has_other_version.then(|| self.tcx.stable_crate_id(id.krate).as_u64()),
            path: self.tcx.def_path(id).to_string_no_crate_verbose(),
        }
    }

    /// rustc only keeps those of functions, and not of variants.
    fn parameter_names(&self) -> &'tcx [Option<Ident>] {
        match self.tcx.def_kind(self.id) {
            DefKind::Fn | DefKind::AssocFn => self.tcx.fn_arg_idents(self.id),
            _ => &[],
        }
    }

    fn result(&self, value: Ty<'tcx>, written: Ty<'tcx>) -> Result<(Type, Returns), Stop<'tcx>> {
        // For a script, a function that never returns is one that returns nothing.
        if value.is_never() {
            let nothing = Type {
                rust: "()".to_owned(),
                luau: LuauType::Nothing,
            };
            return Ok((nothing, Returns::Never));
        }
        if self.has_too_many_results(value) {
            let reason = format!("it gives more than {MOST_RESULTS} results");
            return Err(Stop::Refused(Stage::Result, reason));
        }
        let Some((luau, returns)) = self.given(value, written) else {
            let reason = format!("it gives `{}`", self.short(value, written));
            return Err(Stop::Refused(Stage::Result, reason));
        };
        Ok((self.in_both_languages(value, written, luau), returns))
    }

    /// Whether the pairs in it have more parts than [`MOST_RESULTS`]. It stops there, since a short name can be for a type with
    /// millions of them: a pair of twice the pair before, and so on.
    fn has_too_many_results(&self, value: Ty<'tcx>) -> bool {
        let mut results = 0;
        let mut pending = vec![value];
        while let Some(part) = pending.pop() {
            match *part.kind() {
                ty::Tuple(both) if both.len() == 2 => pending.extend(both),
                ty::Ref(_, to, Mutability::Not) => pending.push(to),
                _ if let Some(inside) = self.inside_option(part) => pending.push(inside),
                _ => results += 1,
            }
            if results > MOST_RESULTS {
                return true;
            }
        }
        false
    }

    /// Whether it is a `Vec<T>`.
    fn is_list(&self, of: Ty<'tcx>) -> bool {
        let definition = of.ty_adt_def();
        definition.is_some_and(|of| self.tcx.is_diagnostic_item(sym::Vec, of.did()))
    }

    /// The `T` of an `Option<T>`.
    fn inside_option(&self, of: Ty<'tcx>) -> Option<Ty<'tcx>> {
        match *of.kind() {
            ty::Adt(option, inside) if self.tcx.is_diagnostic_item(sym::Option, option.did()) => {
                Some(inside.type_at(0))
            }
            _ => None,
        }
    }

    /// What a script gets for a value, and how. `None` if it cannot have it.
    fn given(&self, value: Ty<'tcx>, written: Ty<'tcx>) -> Option<(LuauType, Returns)> {
        if self.held_type(value).is_some() {
            let returns = Returns::Object(self.held_in_source(value)?);
            return Some((self.luau_type(value, written)?, returns));
        }
        if self.is_choice(value) {
            let returns = if value.is_ref() {
                Returns::Borrowed(Box::new(Returns::Item))
            } else {
                Returns::Item
            };
            return Some((self.choice_in_luau(written), returns));
        }
        Some(match *value.kind() {
            _ if let Some(inside) = self.inside_option(value) => {
                let (inside, returns) = self.given(inside, part_of(written, 0))?;
                (or_nil(inside)?, Returns::Optional(Box::new(returns)))
            }
            ty::Tuple(both) if let [one, other] = both[..] => {
                let (one, one_returns) = self.given(one, part_of(written, 0))?;
                let (other, other_returns) = self.given(other, part_of(written, 1))?;
                // For `None`, an `Option` of a pair gives one `nil` and not two, so what comes behind it would move forward by one.
                if one_returns.can_be_shorter() {
                    return None;
                }
                let several = [one, other].into_iter().flat_map(|of| match of {
                    LuauType::Several(all) => all,
                    of => vec![of],
                });
                let several: Vec<_> = several.collect();
                if several.contains(&LuauType::Nothing) {
                    return None;
                }
                (
                    LuauType::Several(several),
                    Returns::Pair(Box::new([one_returns, other_returns])),
                )
            }
            // Luau has a text as its own, so a script cannot tell a copy from it.
            ty::Ref(_, to, Mutability::Not) if self.is_owned_text(to) => {
                (LuauType::Text, Returns::Text)
            }
            ty::Ref(_, to, Mutability::Not) if self.is_copied(to) => {
                let (of, returns) = self.given(to, part_of(written, 0))?;
                (of, Returns::Borrowed(Box::new(returns)))
            }
            _ if self.in_shared_text(value).is_some() => (LuauType::Text, Returns::SharedText),
            _ if !self.implements(self.calls.value, value) => return None,
            ty::Ref(..) => (self.luau_type(value, written)?, Returns::Text),
            _ => (
                self.luau_type(value, written)?,
                Returns::AsItIs(in_source(value)),
            ),
        })
    }

    /// Whether Rust copies the value too, so that a script cannot tell a clone from it.
    fn is_copied(&self, of: Ty<'tcx>) -> bool {
        let copy = self.tcx.lang_items().copy_trait();
        copy.is_some_and(|copy| self.implements(copy, of))
    }

    /// The name of the error's type as a code. For every crate it is the same rule, so it makes no difference if
    /// one knows `luau-vm` and implements its `ErrorCode`.
    fn code(&self, error: Ty<'tcx>, written: Option<Ty<'tcx>>) -> Result<String, Stop<'tcx>> {
        if error.is_unit() {
            return Ok("error".to_owned());
        }
        if !self.implements(self.calls.error, error) {
            let shown = self.short(error, written.unwrap_or(error));
            let reason = format!("it fails with `{shown}`, which is no `Error`");
            return Err(Stop::Refused(Stage::Error, reason));
        }
        let simplified = simplify_type(self.tcx, error.peel_refs(), TreatParams::AsRigid);
        let definition = simplified.and_then(|simplified| simplified.def());
        let code = definition.map(|id| self.tcx.item_name(id).as_str().to_snake_case());
        // Nothing is left of `__`.
        let code = code.filter(|code| code.starts_with(char::is_alphabetic));
        Ok(code.unwrap_or("error".to_owned()))
    }

    fn check_whole(self, arguments: GenericArgsRef<'tcx>) -> Result<(), Stop<'tcx>> {
        let errors = self.ocx.evaluate_obligations_error_on_ambiguity();
        self.check_inferred(arguments)?;
        self.check_no_errors(errors)?;
        if !self
            .ocx
            .resolve_regions(CRATE_DEF_ID, self.env, [])
            .is_empty()
        {
            return refused("a call does not meet its conditions for lifetimes".to_owned());
        }
        Ok(())
    }

    /// A binding has no place for types that rustc cannot find out from the arguments.
    fn check_inferred(&self, arguments: GenericArgsRef<'tcx>) -> Result<(), Stop<'tcx>> {
        let arguments = self.infcx.deeply_resolve_ignoring_regions(arguments);
        let mut arguments = arguments.iter();
        let Some(place) = arguments.position(|argument| argument.has_non_region_infer()) else {
            return Ok(());
        };
        let parameter = self.tcx.generics_of(self.id).param_at(place, self.tcx);
        let kind = self.tcx.def_descr(parameter.def_id);
        refused(format!(
            "nothing in a call tells rustc its {kind} `{}`",
            parameter.name
        ))
    }

    fn implements(&self, trait_id: DefId, candidate: Ty<'tcx>) -> bool {
        self.infcx
            .type_implements_trait(trait_id, [candidate], self.env)
            .must_apply_modulo_regions()
    }

    /// As a signature has it.
    fn in_both_languages(&self, inferred: Ty<'tcx>, written: Ty<'tcx>, luau: LuauType) -> Type {
        let rust = if luau.held().is_empty() && luau.chosen().is_empty() {
            self.inferred_or_written(inferred, written).to_string()
        } else {
            self.short(inferred, written)
        };
        Type { rust, luau }
    }

    /// What a script has for a type, if bindings can have it. An `Option` here is one of a parameter: `given` takes those of results apart.
    fn luau_type(&self, of: Ty<'tcx>, written: Ty<'tcx>) -> Option<LuauType> {
        match *of.kind() {
            _ if self.is_anything(of) => Some(LuauType::Any),
            _ if self.is_choice(of) => Some(self.choice_in_luau(written)),
            ty::Int(IntTy::I64) => Some(LuauType::I64),
            ty::Uint(UintTy::U64) => Some(LuauType::U64),
            ty::Int(_) | ty::Uint(_) | ty::Float(_) => Some(LuauType::Number),
            ty::Bool => Some(LuauType::Boolean),
            _ if self.is_text(of) => Some(LuauType::Text),
            ty::Adt(_, inside)
                if self.is_list(of)
                    && self.luau_type(inside.type_at(0), part_of(written, 0))
                        == Some(LuauType::Text) =>
            {
                Some(LuauType::Texts)
            }
            _ if let Some(inside) = self.inside_option(of) => {
                match self.luau_type(inside, part_of(written, 0))? {
                    LuauType::Nothing | LuauType::Optional(_) | LuauType::Held(..) => None,
                    inside => Some(LuauType::Optional(Box::new(inside))),
                }
            }
            ty::Tuple(of) if of.is_empty() => Some(LuauType::Nothing),
            _ => {
                let of = match *of.kind() {
                    ty::Ref(_, to, _) => to,
                    _ => of,
                };
                let choices = |held_type| (held_type, self.choices_of(of, written.peel_refs()));
                let (held_type, choices) = self.held_type(of).map(choices)?;
                Some(LuauType::Held(held_type, choices))
            }
        }
    }

    /// What the script has chosen for each type parameter of a type that it holds.
    fn choices_of(&self, of: Ty<'tcx>, written: Ty<'tcx>) -> Vec<LuauType> {
        // If the crate has an alias for the whole, nothing has a name.
        let written = match *written.kind() {
            ty::Adt(definition, arguments) if Some(definition) == of.ty_adt_def() => {
                Some(arguments)
            }
            _ => None,
        };
        let all = self.parameters_of(of).into_iter().flatten().enumerate();
        all.filter(|(_, parameter)| parameter.default.is_none())
            .map(|(place, _)| match &written {
                Some(written) => self.choice_in_luau(written.type_at(place)),
                None => LuauType::Any,
            })
            .collect()
    }

    /// How a signature names what the script chooses, by what the crate has there.
    fn choice_in_luau(&self, written: Ty<'tcx>) -> LuauType {
        match *written.peel_refs().kind() {
            ty::Param(parameter) => LuauType::Chosen(self.name_of_parameter(parameter)),
            _ => LuauType::Any,
        }
    }

    /// For `Q` with `K: Borrow<Q>` it is that of `K`, because the script passes the same for both.
    fn name_of_parameter(&self, parameter: ty::ParamTy) -> String {
        let borrowed_from = self.calls.bounds(self.id).into_iter().find_map(|clause| {
            let bound = clause.as_trait_clause()?.skip_binder().trait_ref;
            let is_borrow = self.calls.is_known_as(bound.def_id, &["Borrow"]);
            let ty::Param(owner) = *bound.self_ty().kind() else {
                return None;
            };
            let is_this = is_borrow && *bound.args.type_at(1).kind() == ty::Param(parameter);
            (is_this && owner != parameter).then_some(owner)
        });
        let named = borrowed_from.unwrap_or(parameter);
        name_in_luau(named.name, named.index)
    }

    /// `[u8]`.
    fn is_bytes(&self, of: Ty<'tcx>) -> bool {
        matches!(*of.kind(), ty::Slice(byte) if byte == self.tcx.types.u8)
    }

    /// Whether a script passes a text for it.
    fn is_text(&self, of: Ty<'tcx>) -> bool {
        match *of.kind() {
            ty::Ref(_, to, Mutability::Not) => to.is_str() || self.is_bytes(to),
            _ => self.is_owned_text(of),
        }
    }

    /// The `str` or `[u8]` in a `Cow` of one.
    fn in_shared_text(&self, of: Ty<'tcx>) -> Option<Ty<'tcx>> {
        let ty::Adt(shared, inside) = *of.kind() else {
            return None;
        };
        let text = || inside.types().next();
        self.tcx
            .is_diagnostic_item(sym::Cow, shared.did())
            .then(text)?
            .filter(|&text| text.is_str() || self.is_bytes(text))
    }

    /// `String` or `Vec<u8>`.
    fn is_owned_text(&self, of: Ty<'tcx>) -> bool {
        let ty::Adt(owned, inside) = *of.kind() else {
            return false;
        };
        self.tcx.is_lang_item(owned.did(), LangItem::String)
            || self.tcx.is_diagnostic_item(sym::Vec, owned.did())
                && inside.type_at(0) == self.tcx.types.u8
    }

    /// A type as a reason has it.
    fn short(&self, inferred: Ty<'tcx>, written: Ty<'tcx>) -> String {
        short(self.tcx, self.inferred_or_written(inferred, written))
    }

    /// The type as the crate has it, where rustc cannot infer all of it or the script chooses a part.
    fn inferred_or_written(&self, inferred: Ty<'tcx>, written: Ty<'tcx>) -> Ty<'tcx> {
        let shows_inferred = !inferred.has_non_region_infer() && !self.has_choice(inferred);
        let of = if shows_inferred { inferred } else { written };
        self.tcx.erase_and_anonymize_regions(of)
    }
}

/// The part of a type at this place: what is inside an `Option` or behind a reference, or one of a tuple. If the crate has an alias for
/// the whole, it is the whole.
fn part_of<'tcx>(written: Ty<'tcx>, place: usize) -> Ty<'tcx> {
    match *written.kind() {
        ty::Adt(_, of) => of.get(place).and_then(|of| of.as_type()).unwrap_or(written),
        ty::Tuple(of) => of.get(place).copied().unwrap_or(written),
        ty::Ref(_, to, _) => to,
        _ => written,
    }
}

/// A type of `std` or of Rust itself with its whole path, and a `::` in front of the outermost one, because the short one can be the name of something else in the crate.
fn in_source(of: Ty<'_>) -> String {
    let start = if of.is_adt() { "::" } else { "" };
    let of = with_no_trimmed_paths!(of.to_string());
    format!("{start}{of}")
}
