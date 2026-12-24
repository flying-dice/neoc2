//! The calls that a script can make, as rustc's trait solver sees them with the traits of `luau-vm`.

use rustc_driver::catch_fatal_errors;
use rustc_hir::{
    Mutability,
    def_id::{CRATE_DEF_ID, CrateNum, DefId},
};
use rustc_infer::infer::{BoundRegionConversionTime::FnCall, InferCtxt, TyCtxtInferExt};
use rustc_middle::ty::{
    self, FnSig, GenericArg, GenericArgsRef, Ty, TyCtxt, TypeVisitableExt, TypingMode,
    fast_reject::{TreatParams, simplify_type},
};
use rustc_span::{DUMMY_SP, Symbol, sym};
use rustc_trait_selection::{
    infer::InferCtxtExt,
    traits::{FulfillmentError, Obligation, ObligationCause, ObligationCtxt},
};

use crate::{
    coded::snake_case,
    names::Through,
    source::{Alternatives, Fitting, Returns},
};

pub struct Calls<'tcx> {
    tcx: TyCtxt<'tcx>,
    /// These three are traits of `luau-vm`.
    argument: DefId,
    value: DefId,
    function: DefId,
    error: DefId,
}

/// Why rustc or `luau-vm` does not take a call, and how far it came before that.
type Refusal = (Stage, String);

const UNTOLD: &str = "what it takes leaves a generic parameter open";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Bounds,
    Arguments,
    Result,
    Error,
    Whole,
}

enum Stop<'tcx> {
    Refused(Refusal),
    /// The caller has to choose one of these types.
    Open(Vec<Ty<'tcx>>),
}

impl<'tcx> Calls<'tcx> {
    pub fn new(tcx: TyCtxt<'tcx>, luau_vm: CrateNum) -> Result<Self, String> {
        let find = |name: &str| {
            let mut traits = tcx.traits(luau_vm).iter().copied();
            let found = traits.find(|&id| tcx.item_name(id).as_str() == name);
            found.ok_or_else(|| format!("the crate `luau_vm` has no trait `{name}`"))
        };
        let error = tcx.get_diagnostic_item(Symbol::intern("Error"));
        Ok(Self {
            tcx,
            argument: find("Argument")?,
            value: find("Value")?,
            function: find("Function")?,
            error: error.ok_or("this Rust has no trait `Error`")?,
        })
    }

    /// The bindings for each choice of types that fits, or why there is none.
    pub fn of(&self, id: DefId, path: &str, through: Through) -> Result<Vec<Alternatives>, String> {
        // rustc gives up when it follows a bound without an end. That is only about this function.
        catch_fatal_errors(|| self.choose_types(id, path, through))
            .unwrap_or_else(|_| Err("rustc finds no end to its bounds".to_owned()))
    }

    fn choose_types(
        &self,
        id: DefId,
        path: &str,
        through: Through,
    ) -> Result<Vec<Alternatives>, String> {
        if let Some(reason) = self.is_never_called(id) {
            return Err(reason);
        }
        let mut found = Vec::new();
        let mut refused: Vec<Refusal> = Vec::new();
        let mut ahead = vec![Vec::new()];
        while let Some(chosen) = ahead.pop() {
            let infcx = self.tcx.infer_ctxt().build(TypingMode::non_body_analysis());
            match Call::new(self, &infcx, id, path).bindings(through, &chosen) {
                Ok(bindings) => found.push(bindings),
                Err(Stop::Refused(refusal)) if refused.contains(&refusal) => {}
                Err(Stop::Refused(refusal)) => refused.push(refusal),
                Err(Stop::Open(types)) => {
                    let with = |of: Ty<'tcx>| [&chosen[..], &[of]].concat();
                    ahead.extend(types.into_iter().rev().map(with));
                }
            }
        }
        if found.is_empty() {
            Err(furthest(refused))
        } else {
            Ok(found)
        }
    }

    /// What no choice of types changes. `luau-vm` limits the number of arguments, and so the number
    /// of choices too.
    fn is_never_called(&self, id: DefId) -> Option<String> {
        let tcx = self.tcx;
        let signature = self.written(id);
        let attributes = tcx.codegen_fn_attrs(id);
        if tcx.trait_of_assoc(id).is_some() {
            return Some("it belongs to a trait".to_owned());
        }
        if signature.safety().is_unsafe() && !attributes.safe_target_features {
            return Some("it is unsafe".to_owned());
        }
        if !tcx.is_target_feature_call_safe(&attributes.target_features, &[]) {
            return Some(
                "only code with the same `#[target_feature]` can call it safely".to_owned(),
            );
        }
        if signature.c_variadic() || !self.is_called_with(signature.inputs().len()) {
            return Some("it takes more arguments than `luau-vm` passes".to_owned());
        }
        None
    }

    /// The signature as the crate has it, with type parameters and aliases.
    fn written(&self, id: DefId) -> FnSig<'tcx> {
        let signature = self.tcx.fn_sig(id).instantiate_identity();
        signature.skip_norm_wip().skip_binder()
    }

    /// Whether `luau-vm` calls functions with so many arguments.
    fn is_called_with(&self, arguments: usize) -> bool {
        let tcx = self.tcx;
        let numbers = vec![tcx.types.f64; arguments];
        let signature = tcx.mk_fn_sig_safe_rust_abi(numbers.iter().copied(), tcx.types.unit);
        let function = Ty::new_fn_ptr(tcx, ty::Binder::dummy(signature));
        let of: [GenericArg<'tcx>; 4] = [
            function.into(),
            tcx.lifetimes.re_static.into(),
            Ty::new_tup(tcx, &numbers).into(),
            tcx.types.unit.into(),
        ];
        let infcx = tcx.infer_ctxt().build(TypingMode::non_body_analysis());
        infcx
            .type_implements_trait(self.function, of, ty::ParamEnv::empty())
            .must_apply_modulo_regions()
    }
}

/// All types fit, and still nobody can make the call.
fn refused<'tcx, T>(reason: &str) -> Result<T, Stop<'tcx>> {
    Err(Stop::Refused((Stage::Whole, reason.to_owned())))
}

/// Of several choices, the one that comes furthest says most. If none fits the bounds of the function,
/// the reason names what was tried.
fn furthest(refused: Vec<Refusal>) -> String {
    let Some(stage) = refused.iter().map(|(stage, _)| *stage).max() else {
        return String::new();
    };
    let mut reasons = refused
        .into_iter()
        .filter(|refusal| refusal.0 == stage)
        .map(|(_, reason)| reason);
    if stage != Stage::Bounds {
        return reasons.next().unwrap_or_default();
    }
    let reasons: Vec<_> = reasons.map(|bound| format!("`{bound}`")).collect();
    match &reasons[..] {
        [bound] => format!("{bound} does not hold"),
        bounds => format!("none of these holds: {}", bounds.join(", ")),
    }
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

    fn bindings(self, through: Through, chosen: &[Ty<'tcx>]) -> Result<Alternatives, Stop<'tcx>> {
        let arguments = self.infcx.fresh_args_for_item(DUMMY_SP, self.id);
        if let Through::Alias(alias) = through {
            self.take_types_of(alias, arguments);
        }
        let signature = self.signature(arguments, chosen)?;
        let written = self.calls.written(self.id);
        let (value, error) = self.value_and_error(signature.output());
        let (written_value, written_error) = self.value_and_error(written.output());
        let fitting = Fitting {
            path: self.path,
            parameters: self.parameters(signature, written)?,
            result: self.result(value, written_value)?,
            returns: if value.is_never() {
                Returns::Never
            } else if value.is_ref() {
                Returns::Text
            } else {
                Returns::Other
            },
            code: error
                .map(|error| self.code(error, written_error))
                .transpose()?,
            is_generic: self
                .tcx
                .generics_of(self.id)
                .requires_monomorphization(self.tcx),
        };
        self.check_whole(arguments)?;
        Ok(fitting.bindings())
    }

    /// With the chosen types, if they fit the bounds.
    fn signature(
        &self,
        arguments: GenericArgsRef<'tcx>,
        chosen: &[Ty<'tcx>],
    ) -> Result<FnSig<'tcx>, Stop<'tcx>> {
        let signature = self
            .tcx
            .fn_sig(self.id)
            .instantiate(self.tcx, arguments)
            .skip_norm_wip();
        let signature = self
            .infcx
            .instantiate_binder_with_fresh_vars(DUMMY_SP, FnCall, signature);
        self.choose(signature, chosen)?;
        self.check_bounds(arguments)?;
        let signature =
            self.ocx
                .normalize(&self.cause, self.env, ty::Unnormalized::new_wip(signature));
        self.check_bounds_now()?;
        Ok(self.infcx.deeply_resolve_ignoring_regions(signature))
    }

    /// The type that the function is in has the parameters that the alias gives it.
    fn take_types_of(&self, alias: DefId, arguments: GenericArgsRef<'tcx>) {
        if let Some(block) = self.tcx.inherent_impl_of_assoc(self.id) {
            let own = self
                .tcx
                .type_of(block)
                .instantiate(self.tcx, arguments)
                .skip_norm_wip();
            let others = self.infcx.fresh_args_for_item(DUMMY_SP, alias);
            let alias = self.tcx.type_of(alias).instantiate(self.tcx, others);
            let alias = self.ocx.normalize(&self.cause, self.env, alias);
            // `names` only lists what is there for the alias, so they are equal.
            let _ = self.ocx.eq(&self.cause, self.env, own, alias);
        }
    }

    /// Where Rust lets the caller choose the type of an argument, a script has numbers and texts. So
    /// we decide to try `f64` and `&str`.
    fn choose(&self, signature: FnSig<'tcx>, chosen: &[Ty<'tcx>]) -> Result<(), Stop<'tcx>> {
        let types = &self.tcx.types;
        let mut chosen = chosen.iter();
        for &input in signature.inputs() {
            let input = self.infcx.shallow_resolve(input);
            let (open, choices) = match *input.kind() {
                ty::Infer(ty::TyVar(_)) => {
                    let text = Ty::new_imm_ref(self.tcx, self.during, types.str_);
                    (input, vec![types.f64, text])
                }
                ty::Ref(_, to, Mutability::Not) => {
                    (self.infcx.shallow_resolve(to), vec![types.str_])
                }
                _ => continue,
            };
            if !open.is_ty_var() {
                continue;
            }
            let Some(&of) = chosen.next() else {
                return Err(Stop::Open(choices));
            };
            let _ = self.ocx.eq(&self.cause, self.env, open, of);
        }
        Ok(())
    }

    fn check_bounds(&self, arguments: GenericArgsRef<'tcx>) -> Result<(), Stop<'tcx>> {
        for (clause, _) in self
            .tcx
            .clauses_of(self.id)
            .instantiate(self.tcx, arguments)
        {
            let clause = self.ocx.normalize(&self.cause, self.env, clause);
            let cause = self.cause.clone();
            self.ocx
                .register_obligation(Obligation::new(self.tcx, cause, self.env, clause));
        }
        self.check_bounds_now()
    }

    fn check_bounds_now(&self) -> Result<(), Stop<'tcx>> {
        let errors = self.ocx.try_evaluate_obligations().into_iter();
        // That a type lacks a trait says more than that it also lacks something of the trait.
        match errors.min_by_key(|error| error.root_obligation.predicate.as_trait_clause().is_none())
        {
            Some(error) => {
                let bound = self
                    .infcx
                    .deeply_resolve_ignoring_regions(error.root_obligation.predicate);
                let bound = self.tcx.erase_and_anonymize_regions(bound).to_string();
                Err(Stop::Refused((Stage::Bounds, bound)))
            }
            None => Ok(()),
        }
    }

    fn parameters(
        &self,
        signature: FnSig<'tcx>,
        written: FnSig<'tcx>,
    ) -> Result<Vec<String>, Stop<'tcx>> {
        let inputs = signature.inputs().iter().zip(written.inputs());
        inputs
            .map(|(&input, &written)| {
                let shown = self.shown(input, written);
                // rustc checks later whether the function is content with a text that lives so long.
                let passed = ty::fold_regions(self.tcx, input, |_, _| self.during);
                if self.implements(self.calls.argument, input)
                    && self.ocx.sub(&self.cause, self.env, passed, input).is_ok()
                {
                    Ok(shown)
                } else {
                    Err(Stop::Refused((
                        Stage::Arguments,
                        format!("it takes `{shown}`"),
                    )))
                }
            })
            .collect()
    }

    fn value_and_error(&self, output: Ty<'tcx>) -> (Ty<'tcx>, Option<Ty<'tcx>>) {
        match *output.kind() {
            ty::Adt(result, of) if self.tcx.is_diagnostic_item(sym::Result, result.did()) => {
                (of.type_at(0), Some(of.type_at(1)))
            }
            _ => (output, None),
        }
    }

    fn result(&self, value: Ty<'tcx>, written: Ty<'tcx>) -> Result<String, Stop<'tcx>> {
        // For a script, a function that never returns is one that returns nothing.
        if value.is_never() {
            return Ok("()".to_owned());
        }
        if value.is_ty_var() {
            return refused(UNTOLD);
        }
        let shown = self.shown(value, written);
        if self.implements(self.calls.value, value) {
            Ok(shown)
        } else {
            Err(Stop::Refused((
                Stage::Result,
                format!("it gives `{shown}`"),
            )))
        }
    }

    /// The name of the error's type as a code.
    fn code(&self, error: Ty<'tcx>, written: Option<Ty<'tcx>>) -> Result<String, Stop<'tcx>> {
        if error.has_non_region_infer() {
            return refused(UNTOLD);
        }
        if !self.implements(self.calls.error, error) {
            let shown = self.shown(error, written.unwrap_or(error));
            let reason = format!("it fails with `{shown}`, which is no `Error`");
            return Err(Stop::Refused((Stage::Error, reason)));
        }
        let of = simplify_type(self.tcx, error.peel_refs(), TreatParams::AsRigid);
        let named = of.and_then(|of| of.def());
        Ok(named.map_or("error".to_owned(), |id| {
            snake_case(self.tcx.item_name(id).as_str())
        }))
    }

    fn check_whole(self, arguments: GenericArgsRef<'tcx>) -> Result<(), Stop<'tcx>> {
        let errors = self.ocx.evaluate_obligations_error_on_ambiguity();
        let arguments = self.infcx.deeply_resolve_ignoring_regions(arguments);
        if errors.into_iter().next().is_some() || arguments.has_non_region_infer() {
            return refused(UNTOLD);
        }
        if !self
            .ocx
            .resolve_regions(CRATE_DEF_ID, self.env, [])
            .is_empty()
        {
            return refused("it needs a text that lives longer than the call");
        }
        Ok(())
    }

    fn implements(&self, of: DefId, by: Ty<'tcx>) -> bool {
        self.infcx
            .type_implements_trait(of, [by], self.env)
            .must_apply_modulo_regions()
    }

    /// A type as rustc's messages have it, or as the crate has it where rustc cannot tell all of it.
    fn shown(&self, of: Ty<'tcx>, written: Ty<'tcx>) -> String {
        let of = if of.has_non_region_infer() {
            written
        } else {
            of
        };
        self.tcx.erase_and_anonymize_regions(of).to_string()
    }
}
