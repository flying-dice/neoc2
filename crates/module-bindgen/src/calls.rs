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
use rustc_infer::{
    infer::{BoundRegionConversionTime::FnCall, InferCtxt},
    traits::util::elaborate,
};
use rustc_middle::ty::{
    self, AdtDef, FnSig, GenericArg, GenericArgsRef, IntTy, ParamTy, Ty, TyCtxt,
    TypeSuperVisitable, TypeVisitable, TypeVisitableExt, TypeVisitor, UintTy,
    fast_reject::{TreatParams, simplify_type},
    print::with_no_trimmed_paths,
};
use rustc_span::{DUMMY_SP, Ident, Symbol, kw, sym};
use rustc_trait_selection::{
    infer::InferCtxtExt,
    traits::{FulfillmentError, Obligation, ObligationCause, ObligationCtxt, TraitErrors},
};

use crate::{
    names::Through,
    plan::{Definition, HeldType, LuauType, Parameter, System, Systems, Type, is_luau_name},
    rustc::{short, solve},
    source::{Alternatives, Fitting, HeldInSource, Passed, Returns},
};

/// What decides about a call: four traits, Rust's own `Error` and three of `luau-vm`, two types of `luau-vm`, the public paths of
/// types, and the system that rustc works for.
pub struct Calls<'tcx> {
    tcx: TyCtxt<'tcx>,
    argument: DefId,
    value: DefId,
    function: DefId,
    error: DefId,
    /// `luau-vm`'s `Item`, which stands for a type that the script chooses.
    item: Ty<'tcx>,
    /// Its `Anything`, for a value that a function only takes.
    anything: AdtDef<'tcx>,
    /// The types that the crate has a public name for, also those of other crates.
    paths_of_types: HashMap<DefId, String>,
    system: System,
}

/// Functions of Rust itself that abort the program: a type by whose name rustc knows the crate, and the path in that crate.
/// Another function that calls one of them is still offered, because its signature does not say so. `std::process::exit` is
/// none: it ends the program as a script may want it.
const ABORTING: &[(Symbol, &str)] = &[
    // `alloc`
    (sym::Vec, "::alloc::handle_alloc_error"),
    // `std`
    (sym::HashMap, "::process::abort"),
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
        paths_of_types: HashMap<DefId, String>,
        system: System,
    ) -> Result<Self, String> {
        let find = |name: &str| {
            let mut traits = tcx.traits(luau_vm).iter().copied();
            let found = traits.find(|&id| tcx.item_name(id).as_str() == name);
            found.ok_or_else(|| format!("the crate `luau_vm` has no trait `{name}`"))
        };
        let find_struct = |name: &str| {
            let mut all = tcx.module_children(luau_vm.as_def_id()).iter();
            let found = all.find_map(|child| match child.res {
                Res::Def(DefKind::Struct, id) if child.ident.as_str() == name => Some(id),
                _ => None,
            });
            let id = found.ok_or_else(|| format!("the crate `luau_vm` has no struct `{name}`"))?;
            Ok::<_, String>(tcx.adt_def(id))
        };
        let error = tcx.get_diagnostic_item(Symbol::intern("Error"));
        Ok(Self {
            tcx,
            argument: find("Argument")?,
            value: find("Value")?,
            function: find("Function")?,
            error: error.ok_or("this Rust has no trait `Error`")?,
            item: Ty::new_adt(tcx, find_struct("Item")?, ty::List::empty()),
            anything: find_struct("Anything")?,
            paths_of_types,
            system,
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
        let is_of_rust = [sym::Vec, sym::HashMap]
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

/// The names of these type parameters in the Luau types. If Luau cannot have one, as with `impl Trait` or a letter such as `ö`, it is
/// `T` and its place, counted from 1, and a `_` if another one has that name.
fn names_in_luau(all: &[Symbol]) -> Vec<String> {
    let named = all.iter().enumerate().map(|(place, name)| {
        if is_luau_name(name.as_str()) {
            return name.as_str().to_owned();
        }
        let mut made_up = format!("T{}", place + 1);
        while all.iter().any(|other| other.as_str() == made_up) {
            made_up.push('_');
        }
        made_up
    });
    named.collect()
}

fn mentions<'tcx>(clause: ty::Clause<'tcx>, of: Ty<'tcx>) -> bool {
    clause.visit_with(&mut BreakAt(of)).is_break()
}

/// Ends where it finds this type.
struct BreakAt<'tcx>(Ty<'tcx>);

impl<'tcx> TypeVisitor<TyCtxt<'tcx>> for BreakAt<'tcx> {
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
        let (value, error) = self.calls.value_and_error(signature.output());
        let (written_value, written_error) = self.calls.value_and_error(written.output());
        let parameters = self.parameters(signature, written)?;
        if value.is_ty_var() || error.is_some_and(|error| error.has_non_region_infer()) {
            self.check_inferred(arguments)?;
        }
        let (result, result_in_source) = self.result(value, written_value)?;
        let fitting = Fitting {
            function: self.tcx.def_path_hash(self.id),
            path: self.path,
            parameters,
            result_in_source,
            result,
            code: error
                .map(|error| self.code(error, written_error))
                .transpose()?,
            is_generic: self
                .tcx
                .generics_of(self.id)
                .requires_monomorphization(self.tcx),
        };
        let is_in_a_block = self.tcx.is_foreign_item(self.id);
        self.check_whole(arguments)?;
        if is_in_a_block {
            let reason = "a compiled crate does not say whether its `extern` block is hidden";
            return refused(reason.to_owned());
        }
        Ok(fitting.bindings())
    }

    /// With the chosen types, if they fit the bounds.
    fn signature(
        &self,
        arguments: GenericArgsRef<'tcx>,
        chosen: &[Choice<'tcx>],
    ) -> Result<FnSig<'tcx>, Stop<'tcx>> {
        let signature = self
            .tcx
            .fn_sig(self.id)
            .instantiate(self.tcx, arguments)
            .skip_norm_wip();
        let signature = self
            .infcx
            .instantiate_binder_with_fresh_vars(DUMMY_SP, FnCall, signature);
        // Before the types of the signature: rustc reports a problem once, and a bound says more about it.
        self.register_bounds(arguments);
        let signature =
            self.ocx
                .normalize(&self.cause, self.env, ty::Unnormalized::new_wip(signature));
        self.check_no_errors(self.ocx.try_evaluate_obligations())?;
        self.choose_for_containers(signature);
        self.choose(signature, chosen)?;
        Ok(self.infcx.deeply_resolve_ignoring_regions(signature))
    }

    /// The type that the function is in, or that it makes as a variant, is the one of the alias.
    fn take_types_of(&self, alias: DefId, arguments: GenericArgsRef<'tcx>) {
        let of_alias = self.infcx.fresh_args_for_item(DUMMY_SP, alias);
        let types = [(self.tcx.parent(self.id), arguments), (alias, of_alias)];
        let [own, alias] = types.map(|(id, arguments)| {
            let of = self.tcx.type_of(id).instantiate(self.tcx, arguments);
            self.ocx.normalize(&self.cause, self.env, of)
        });
        // `names` only lists what is there for the alias, so they are equal.
        let _ = self.ocx.eq(&self.cause, self.env, own, alias);
    }

    /// Where Rust lets the caller choose the type of an argument, a script has numbers and texts. So
    /// we decide to try `f64` and `&str`. An argument that the function only takes can be `Anything` first. For a `Vec<T>` a script has a
    /// table of texts, or a `Vec` of `Item` that it holds.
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
                // The others are for a function that rustc then refuses, as one that demands a type without a destructor.
                choices.insert(0, self.anything());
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
    /// type stands for all: `luau-vm`'s `Item`. A parameter with a default gets that, such as the hasher of a `HashMap`. What is in a
    /// `Vec` that the function takes is left to `choose`, because a script can also pass a table of texts there.
    fn choose_for_containers(&self, signature: FnSig<'tcx>) {
        let (value, _) = self.calls.value_and_error(signature.output());
        let resolved = |of| self.infcx.deeply_resolve_ignoring_regions(of);
        let inputs = signature.inputs().iter().map(|&input| resolved(input));
        let lists: Vec<_> = inputs
            .map(|input| self.inside_option(input).unwrap_or(input))
            .filter(|&input| self.inside_list(input).is_some())
            .collect();
        let types = signature.inputs().iter().copied().chain([value]);
        for part in types.flat_map(|of| resolved(of).walk()) {
            let Some(of) = part.as_type() else {
                continue;
            };
            let Some((_, parameters)) = self.parameters_of(of) else {
                continue;
            };
            for parameter in parameters {
                if parameter.default.is_none() && lists.contains(&of) {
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

    /// The definition of a type that scripts could hold, and its type parameters. It must be a struct, enum or union without lifetime or
    /// const parameters. Scripts have something of their own for texts, `Option` and `Result`.
    fn parameters_of(&self, of: Ty<'tcx>) -> Option<(DefId, Vec<TypeParameter<'tcx>>)> {
        let ty::Adt(definition, arguments) = *of.kind() else {
            return None;
        };
        let id = definition.did();
        // `luau-vm` gives and takes these in ways of their own, such as `Item`. Others in it are like those of any crate.
        let is_special = id.krate == self.calls.anything.did().krate
            && (!arguments.is_empty() || self.implements(self.calls.argument, of));
        if is_special || self.is_owned_text(of) || self.calls.is_known_as(id, &["Option", "Result"])
        {
            return None;
        }
        let parameters = self.tcx.generics_of(id).own_params.iter().zip(arguments);
        let parameters = parameters.map(|(parameter, argument)| {
            let default = parameter.default_value(self.tcx);
            let default =
                default.map(|default| default.instantiate(self.tcx, arguments).skip_norm_wip());
            Some(TypeParameter {
                name: parameter.name,
                argument: argument.as_type()?,
                default: default.and_then(GenericArg::as_type),
            })
        });
        Some((id, parameters.collect::<Option<_>>()?))
    }

    /// A text of the script, which lives for the call.
    fn text(&self) -> Ty<'tcx> {
        Ty::new_imm_ref(self.tcx, self.during, self.tcx.types.str_)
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

    /// The signature with the names of the type parameters that rustc does not know, or that the script chooses, and what rustc
    /// knows for the others.
    fn written_with_choices(&self, arguments: GenericArgsRef<'tcx>) -> FnSig<'tcx> {
        let arguments = self.infcx.deeply_resolve_ignoring_regions(arguments);
        let own = ty::GenericArgs::identity_for_item(self.tcx, self.id);
        let arguments = own
            .iter()
            .zip(arguments)
            .map(|(own, argument)| match argument.as_type() {
                Some(of) if !of.has_non_region_infer() && !self.has_choice(of) => argument,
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
        if input.is_ty_var() {
            return Some((input, vec![types.f64, self.text()]));
        }
        match *input.kind() {
            ty::Ref(_, to, Mutability::Not) => {
                let to = self.infcx.shallow_resolve(to);
                to.is_ty_var().then(|| (to, vec![types.str_]))
            }
            _ if let Some(inside) = self.inside_option(input) => self.open_type(inside),
            _ if let Some(inside) = self.inside_list(input) => {
                let (open, choices) = self.open_type(inside)?;
                // A script passes a table of texts, or a `Vec` that it holds.
                let is_whole = open == self.infcx.shallow_resolve(inside);
                let choices = if is_whole {
                    vec![self.text(), self.calls.item]
                } else {
                    choices
                };
                Some((open, choices))
            }
            _ => None,
        }
    }

    /// rustc reports a problem once. So what follows from a bound, such as `F::Output: ToString`, comes after
    /// it, wherever the function has it.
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

    fn parameters(
        &self,
        signature: FnSig<'tcx>,
        written: FnSig<'tcx>,
    ) -> Result<Vec<(Parameter, Passed)>, Stop<'tcx>> {
        let inputs = signature.inputs().iter().zip(written.inputs());
        // `zip` stops at the shorter one, so that each input needs a name or `None`.
        let names = self.parameter_names().iter().copied();
        inputs
            .zip(names.chain(iter::repeat(None)))
            .map(|((&input, &written), name)| {
                // rustc checks later whether the function is content with a text that lives so long.
                let during_call = ty::fold_regions(self.tcx, input, |_, _| self.during);
                let passed = self.passed(input, written);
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

    /// How a binding names a held type. Without a public path, as for one of a crate that this crate only uses
    /// itself, rustc still finds it out from the function. But often not what is in one with type parameters: so the first attempt has
    /// the path that rustc prints, such as `std::vec::Vec`.
    fn held_in_source(&self, held: Ty<'tcx>) -> Option<HeldInSource> {
        let of = self.held_type(held)?;
        let is_hidden = !of.hidden_on.is_empty();
        let path = if is_hidden && of.parameters.is_empty() {
            "_".to_owned()
        } else {
            of.in_source()
        };
        // Every binding can name what `std` has.
        let mut crates = of.definitions.keys().map(|one| &*one.crate_name);
        let is_of_rust = crates.any(|name| ["alloc", "core", "std"].contains(&name));
        let can_be_wrong = is_hidden && !is_of_rust;
        Some(HeldInSource { path, can_be_wrong })
    }

    /// `None` if `luau-vm` does not have this type for a function.
    fn passed(&self, input: Ty<'tcx>, written: Ty<'tcx>) -> Option<Passed> {
        if self.is_anything(input) {
            return Some(Passed::AsItIs("::luau_vm::Anything".to_owned()));
        }
        let optional = self.inside_option(input);
        let (choice, written_choice) = match optional {
            Some(inside) => (inside, part_of(written, 0)),
            None => (input, written),
        };
        if let Some((_, is_borrowed)) = self.chosen(choice, written_choice) {
            return Some(Passed::Chosen {
                needs_key: self.orders_or_hashes(written_choice.peel_refs()),
                is_borrowed,
                is_optional: optional.is_some(),
            });
        }
        if let Some(path) = self.held_in_source(input) {
            let is_copied = self.infcx.type_is_copy_modulo_regions(self.env, input);
            return Some(if is_copied {
                Passed::Copied(path)
            } else {
                Passed::Taken(path)
            });
        }
        if !self.implements(self.calls.argument, input) {
            return None;
        }
        Some(match *input.kind() {
            ty::Ref(_, to, mutability) if let Some(of) = self.held_in_source(to) => {
                Passed::Borrowed(mutability.ref_prefix_str(), of)
            }
            _ => Passed::AsItIs(in_source(self.tcx.erase_and_anonymize_regions(input))),
        })
    }

    /// What the script chooses, if this is an `Item` or a `&Item`, and whether it is a `&Item`.
    fn chosen(&self, of: Ty<'tcx>, written: Ty<'tcx>) -> Option<(LuauType, bool)> {
        let (inside, is_borrowed) = match *of.kind() {
            ty::Ref(_, to, Mutability::Not) => (to, true),
            _ => (of, false),
        };
        if inside != self.calls.item {
            return None;
        }
        let name = match *written.peel_refs().kind() {
            ty::Param(parameter) => LuauType::Chosen(self.name_of_parameter(parameter)),
            _ => LuauType::Any,
        };
        Some((name, is_borrowed))
    }

    /// For `Q` with `K: Borrow<Q>` it is that of `K`, because the script passes the same for both.
    fn name_of_parameter(&self, parameter: ParamTy) -> String {
        let borrowed_from = elaborate(self.tcx, self.calls.bounds(self.id)).find_map(|clause| {
            let bound = clause.as_trait_clause()?.skip_binder().trait_ref;
            let is_borrow = self.calls.is_known_as(bound.def_id, &["Borrow"]);
            let ty::Param(owner) = *bound.self_ty().kind() else {
                return None;
            };
            let is_this = is_borrow && *bound.args.type_at(1).kind() == ty::Param(parameter);
            (is_this && owner != parameter).then_some(owner)
        });
        let place = borrowed_from.unwrap_or(parameter).index;
        let generics = self.tcx.generics_of(self.id);
        let all: Vec<_> = (0..generics.count())
            .map(|place| generics.param_at(place, self.tcx).name)
            .collect();
        names_in_luau(&all).swap_remove(place as usize)
    }

    /// Whether the function asks for an order or a hash of a type parameter.
    fn orders_or_hashes(&self, written: Ty<'tcx>) -> bool {
        // With those of its traits, such as `Ord` for a trait that demands it.
        elaborate(self.tcx, self.calls.bounds(self.id)).any(|clause| {
            let bound = clause.as_trait_clause();
            bound.is_some_and(|bound| {
                // As in `&K: Ord` for a `K`.
                bound.skip_binder().self_ty().peel_refs() == written
                    && self
                        .calls
                        .is_known_as(bound.def_id(), &["Ord", "PartialOrd", "Hash"])
            })
        })
    }

    /// `None` for a type whose values scripts cannot hold: a type parameter without a default can only be what the script
    /// chooses.
    fn held_type(&self, of: Ty<'tcx>) -> Option<HeldType> {
        let (id, parameters) = self.parameters_of(of)?;
        let all: Vec<_> = parameters.iter().map(|parameter| parameter.name).collect();
        let mut names = Vec::new();
        for (name, parameter) in names_in_luau(&all).into_iter().zip(parameters) {
            if parameter.argument != parameter.default.unwrap_or(self.calls.item) {
                return None;
            }
            if parameter.default.is_none() {
                names.push(name);
            }
        }
        let path = self.calls.paths_of_types.get(&id).cloned();
        let on = Systems::from([self.calls.system.clone()]);
        Some(HeldType {
            parameters: names,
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
                _ if let Some(inside) = self.inside_option(part) => pending.push(inside),
                _ => results += 1,
            }
            if results > MOST_RESULTS {
                return true;
            }
        }
        false
    }

    /// The `T` of a `Vec<T>`.
    fn inside_list(&self, of: Ty<'tcx>) -> Option<Ty<'tcx>> {
        self.inside(sym::Vec, of)
    }

    /// The `T` of an `Option<T>`.
    fn inside_option(&self, of: Ty<'tcx>) -> Option<Ty<'tcx>> {
        self.inside(sym::Option, of)
    }

    /// The first argument of a type that rustc knows by this name.
    fn inside(&self, known: Symbol, of: Ty<'tcx>) -> Option<Ty<'tcx>> {
        match *of.kind() {
            ty::Adt(found, arguments) if self.tcx.is_diagnostic_item(known, found.did()) => {
                Some(arguments.type_at(0))
            }
            _ => None,
        }
    }

    /// What a script gets for a value, and how. `None` if it cannot have it.
    fn given(&self, value: Ty<'tcx>, written: Ty<'tcx>) -> Option<(LuauType, Returns)> {
        if let Some(of) = self.held_in_source(value) {
            return Some((self.luau_type(value, written)?, Returns::Object(of)));
        }
        if let Some((of, is_borrowed)) = self.chosen(value, written) {
            let returns = if is_borrowed {
                Returns::BorrowedItem
            } else {
                Returns::AsItIs("::luau_vm::Item".to_owned())
            };
            return Some((of, returns));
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
            _ if !self.implements(self.calls.value, value) => return None,
            ty::Ref(..) => (self.luau_type(value, written)?, Returns::Text),
            _ => (
                self.luau_type(value, written)?,
                Returns::AsItIs(in_source(value)),
            ),
        })
    }

    /// The name of the error's type as a code. For every crate it is the same rule, so it makes no difference if
    /// one knows `luau-vm` and implements its `ErrorCode`.
    fn code(&self, error: Ty<'tcx>, written: Option<Ty<'tcx>>) -> Result<String, Stop<'tcx>> {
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

    /// The type for a signature: `luau` with its name in Rust, which is short if scripts hold a value in it.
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
        if self.is_anything(of) {
            return Some(LuauType::Any);
        }
        if let Some((chosen, _)) = self.chosen(of, written) {
            return Some(chosen);
        }
        match *of.kind() {
            ty::Int(IntTy::I64) => Some(LuauType::I64),
            ty::Uint(UintTy::U64) => Some(LuauType::U64),
            ty::Int(_) | ty::Uint(_) | ty::Float(_) => Some(LuauType::Number),
            ty::Bool => Some(LuauType::Boolean),
            ty::Ref(_, to, Mutability::Not) if to.is_str() || self.is_bytes(to) => {
                Some(LuauType::Text)
            }
            ty::Adt(..) if self.is_owned_text(of) => Some(LuauType::Text),
            _ if let Some(inside) = self.inside_list(of)
                && let Some(LuauType::Text) = self.luau_type(inside, part_of(written, 0)) =>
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
                let held_type = self.held_type(of)?;
                Some(LuauType::Held(
                    held_type,
                    self.choices_of(of, written.peel_refs()),
                ))
            }
        }
    }

    /// What the script has chosen for each type parameter of a type that it holds.
    fn choices_of(&self, of: Ty<'tcx>, written: Ty<'tcx>) -> Vec<LuauType> {
        let all = self.parameters_of(of).map(|(_, parameters)| parameters);
        let written = self
            .parameters_of(written)
            .map(|(_, parameters)| parameters);
        let all = all.into_iter().flatten().enumerate();
        all.filter(|(_, parameter)| parameter.default.is_none())
            .map(|(place, parameter)| {
                let written = written.as_ref().and_then(|written| written.get(place));
                let chosen =
                    written.and_then(|written| self.chosen(parameter.argument, written.argument));
                chosen.map_or(LuauType::Any, |(chosen, _)| chosen)
            })
            .collect()
    }

    /// `[u8]`.
    fn is_bytes(&self, of: Ty<'tcx>) -> bool {
        matches!(*of.kind(), ty::Slice(byte) if byte == self.tcx.types.u8)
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

/// The type at this place in the angle brackets or in the tuple. If the crate has an alias for the whole, nothing has a name.
fn part_of<'tcx>(written: Ty<'tcx>, place: usize) -> Ty<'tcx> {
    let part = match *written.kind() {
        ty::Adt(_, of) => of.get(place).and_then(|of| of.as_type()),
        ty::Tuple(of) => of.get(place).copied(),
        _ => None,
    };
    part.unwrap_or(written)
}

/// A type of `std` or of Rust itself with its whole path, and a `::` in front of the outermost one, because the short one can be the name of
/// something else in the crate.
fn in_source(of: Ty<'_>) -> String {
    let start = if of.is_adt() { "::" } else { "" };
    let of = with_no_trimmed_paths!(of.to_string());
    format!("{start}{of}")
}
