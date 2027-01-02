//! Turns a compiled Rust crate into a plan for a Luau module: what scripts get of it, and why not the
//! rest. `requirements/MODULE-BINDGEN.md` says what for.
//!
//! What uses this library needs `#![feature(rustc_private)]` and `extern crate rustc_driver;` too, and its name
//! in `.cargo/config.toml`. Otherwise it does not link.
#![feature(rustc_private)]

extern crate rustc_attr_ir;
extern crate rustc_data_structures;
extern crate rustc_driver;
extern crate rustc_errors;
extern crate rustc_feature;
extern crate rustc_hir;
extern crate rustc_infer;
extern crate rustc_interface;
extern crate rustc_lexer;
extern crate rustc_middle;
extern crate rustc_resolve;
extern crate rustc_session;
extern crate rustc_span;
extern crate rustc_structures;
extern crate rustc_trait_selection;

mod bindings;
mod build;
mod calls;
pub mod cargo;
mod left_out;
mod names;
mod native;
mod places;
pub mod plan;
mod report;
mod rustc;
mod source;
mod systems;
#[cfg(test)]
mod tests;
mod tree;
mod types;

use std::{collections::BTreeSet, error::Error};

use rustc_data_structures::fx::FxIndexSet;
use rustc_hir::{
    def::{CtorKind, DefKind},
    def_id::{CrateNum, DefId},
};
use rustc_middle::ty::TyCtxt;
use rustc_resolve::rustdoc;

use calls::Calls;
pub use left_out::LeftOut;
use names::{Named, Target};
pub use native::{NativePlan, SystemPlan};
use plan::{Answer, Binding, Item, Loop, Offer, Origin, Plan, System, Systems};
use rustc::Rustc;
use source::{Alternatives, Host};

const LUAU_VM: &str = "luau_vm";
const NEOC_MODULE: &str = "neoc_module";

/// Plans the module of a compiled crate. The arguments are for rustc, which must find the crate,
/// `luau_vm`, and those that they use. They also say for which system.
pub fn plan(crate_name: &str, rustc_arguments: &[String]) -> Result<Plan, Box<dyn Error>> {
    plan_for(crate_name, rustc_arguments, false)
}

/// Plans one native module of a compiled crate for several systems, each with its own arguments for rustc. As [`plan`],
/// and rustc must find `neoc_module` too. rustc has built the source of the library for each of the systems.
///
/// Fails if `left_out` leaves a doubt about what to take from one of the systems.
pub fn native_plan(
    crate_name: &str,
    systems: &[&[String]],
    left_out: &LeftOut,
) -> Result<NativePlan, Box<dyn Error>> {
    // One after another, since rustc needs much memory for each.
    let plans = systems
        .iter()
        .map(|arguments| plan_for(crate_name, arguments, true).map(SystemPlan));
    let plan = NativePlan::merge(plans.collect::<Result<Vec<_>, _>>()?, left_out)?;
    for arguments in systems {
        plan.build_source(arguments)?;
    }
    Ok(plan)
}

/// What [`plan`] gives, and what a native module has for the same system, without planning twice. To merge plans
/// for several systems, give the first to [`Plan::merge`] and the second to [`NativePlan::merge`]. The source of the
/// library is not built yet: see [`NativePlan::build_source`].
pub fn plan_with_native(
    crate_name: &str,
    rustc_arguments: &[String],
) -> Result<(Plan, SystemPlan), Box<dyn Error>> {
    let mut plan = plan_for(crate_name, rustc_arguments, true)?;
    let native = SystemPlan(plan.clone());
    plan.forget_native();
    Ok((plan, native))
}

/// For a native module, each binding also says what the module gets for it.
fn plan_for(
    crate_name: &str,
    rustc_arguments: &[String],
    has_native_module: bool,
) -> Result<Plan, Box<dyn Error>> {
    if !rustc_lexer::is_ident(crate_name) {
        return Err(format!("`{crate_name}` cannot be the name of a crate").into());
    }
    let rustc = Rustc {
        arguments: rustc_arguments,
    };
    if has_native_module {
        // Asked on its own, so that the error names what the package lacks.
        let alone = format!("extern crate r#{NEOC_MODULE};");
        rustc.analyze(&alone, |_| ()).map_err(|error| {
            format!("a native module needs the package to use `neoc-module`: {error}")
        })?;
    }
    // rustc sorts crates so that each comes after those that it uses, and otherwise as the source names them.
    // So what comes before this crate is all that it uses, which `names::public_items` relies on. The last name
    // is for reasons with `String` in them, and not `alloc::string::String`.
    let mut names = FxIndexSet::from_iter([crate_name, LUAU_VM]);
    names.extend(has_native_module.then_some(NEOC_MODULE));
    names.insert("std");
    let crates: String = names
        .iter()
        .map(|name| format!("extern crate r#{name};"))
        .collect();
    let unbuilt = rustc.analyze(&crates, |tcx| {
        find_items(tcx, crate_name, has_native_module)
    })??;
    let native_host = has_native_module.then(|| Host::native(crate_name));
    let built = build::build(&rustc, &crates, unbuilt.calls, native_host)?;
    let mut built = built.into_iter();
    let systems = Systems::from([unbuilt.system]);
    let items = unbuilt.items.into_iter().map(|item| Item {
        path: item.path,
        kind: item.kind,
        documentation: item.documentation,
        systems: systems.clone(),
        missing: Vec::new(),
        origin: item.origin,
        answer: match item.found {
            Found::Table(entries) => Answer::Offered(Offer::Table(entries.map(|entries| {
                match entries.and_then(|()| built.next().expect("each has an answer")) {
                    Ok(entries) => Loop::Offered(Box::new(entries)),
                    Err(reason) => Loop::NotAvailable(reason),
                }
            }))),
            Found::Calls(count) => answer_of_function(built.by_ref().take(count)),
            Found::Nothing(reason) => Answer::NotAvailable(reason),
        },
    });
    let mut items: Vec<_> = items.collect();
    let own_allocator = if unbuilt.has_allocator {
        systems.clone()
    } else {
        Systems::new()
    };
    if has_native_module {
        build::build_native_functions(&rustc, &crates, &mut items)?;
    }
    // Items with the same path stay in the order that the crate gives them.
    items.sort_by(|one, other| one.names().cmp(other.names()));
    let mut plan = Plan {
        crate_name: crate_name.to_owned(),
        crate_ids: BTreeSet::from([unbuilt.crate_id]),
        systems,
        items,
        own_allocator,
    };
    plan.drop_useless_loops();
    Ok(plan)
}

fn answer_of_function(built: impl Iterator<Item = Result<Binding, String>>) -> Answer {
    let mut accepted = Vec::new();
    let mut refused = None;
    for answer in built {
        match answer {
            Ok(binding) => accepted.push(binding),
            Err(message) => refused = refused.or(Some(message)),
        }
    }
    match refused {
        Some(message) if accepted.is_empty() => {
            Answer::NotAvailable(format!("rustc refuses it: {message}"))
        }
        _ if has_ambiguous_result(&accepted) => Answer::NotAvailable(
            "what a script passes, such as nil, does not always say the type of the result"
                .to_owned(),
        ),
        _ => Answer::Offered(Offer::Function(accepted)),
    }
}

/// Whether two of these can get the same arguments, but have results of different types. A script would get the result of the first one,
/// whatever its own types say. Only what rustc accepts counts, since a script never calls the others.
fn has_ambiguous_result(bindings: &[Binding]) -> bool {
    bindings.iter().enumerate().any(|(place, one)| {
        bindings[..place]
            .iter()
            .any(|other| one.result.luau != other.result.luau && one.shares_a_call_with(other))
    })
}

/// What rustc knows of the crate, before it has built anything.
struct Unbuilt {
    crate_id: u64,
    system: System,
    /// Whether a crate has a global allocator. Only asked for a native module.
    has_allocator: bool,
    items: Vec<UnbuiltItem>,
    calls: Vec<Alternatives>,
}

/// As in an [`Item`], but without an answer.
struct UnbuiltItem {
    path: String,
    kind: &'static str,
    documentation: String,
    origin: Origin,
    found: Found,
}

enum Found {
    /// If Rust can loop over values of this type, either the next one of the calls is for that, or this is why scripts cannot.
    Table(Option<Result<(), String>>),
    /// So many of the calls, from where those of the item before end.
    Calls(usize),
    Nothing(String),
}

/// Without the whole crates, rustc would refuse each call for the same reason.
fn check_crates(tcx: TyCtxt<'_>) -> Result<(), String> {
    for &krate in tcx.crates(()) {
        let source = tcx.used_crate_source(krate);
        if source.rlib.is_none() && source.dylib.is_none() {
            let name = tcx.crate_name(krate);
            return Err(format!(
                "of the crate `{name}`, rustc only finds the metadata that `cargo check` writes"
            ));
        }
    }
    Ok(())
}

fn find_items(
    tcx: TyCtxt<'_>,
    crate_name: &str,
    has_native_module: bool,
) -> Result<Unbuilt, String> {
    check_crates(tcx)?;
    let krate = find_crate(tcx, crate_name)?;
    let public_items = names::public_items(tcx, krate, crate_name);
    let paths_of_types = names::paths_of_types(tcx, &public_items);
    let target = &tcx.sess.target;
    let system = System {
        os: target.os.desc_symbol().to_string(),
        arch: target.arch.desc_symbol().to_string(),
    };
    let neoc_module = has_native_module.then(|| find_crate(tcx, NEOC_MODULE));
    let calls = Calls::new(
        tcx,
        find_crate(tcx, LUAU_VM)?,
        neoc_module.transpose()?,
        paths_of_types,
        system.clone(),
    )?;
    let mut unbuilt = Unbuilt {
        crate_id: tcx.stable_crate_id(krate).as_u64(),
        system,
        has_allocator: has_native_module
            && tcx
                .crates(())
                .iter()
                .any(|&krate| tcx.has_global_allocator(krate)),
        items: Vec::new(),
        calls: Vec::new(),
    };
    for named in public_items {
        let (kind, documentation) = match named.target {
            Target::Defined(id) => (tcx.def_descr(id), documentation(tcx, id)),
            Target::Primitive(_) => ("primitive type", String::new()),
        };
        let found = add_calls(tcx, &calls, &named, &mut unbuilt.calls);
        let function = function_of(tcx, named.target);
        let origin = Origin {
            paths: named.paths,
            function: function.map(|id| format!("{:?}", tcx.def_path_hash(id))),
        };
        unbuilt.items.push(UnbuiltItem {
            path: named.path,
            kind,
            documentation,
            origin,
            found,
        });
    }
    Ok(unbuilt)
}

/// As rustdoc reads it, so without the spaces that all lines begin with.
fn documentation(tcx: TyCtxt<'_>, id: DefId) -> String {
    let attributes = tcx.attrs_for_def(id).iter();
    let attributes = attributes.map(|attribute| (attribute, None));
    let (fragments, _) = rustdoc::attrs_to_doc_fragments(attributes, true);
    let mut documentation = String::new();
    for fragment in &fragments {
        rustdoc::add_doc_fragment(&mut documentation, fragment);
    }
    // One of Rust itself can say that it will be later.
    if let Some(deprecated) = tcx.lookup_deprecation(id).filter(|one| one.is_in_effect()) {
        let note = deprecated
            .note
            .map_or(String::new(), |note| format!(": {note}"));
        // Each fragment ends its line.
        documentation.truncate(documentation.trim_end().len());
        if !documentation.is_empty() {
            documentation.push_str("\n\n");
        }
        documentation.push_str(&format!("**Deprecated**{note}"));
    }
    documentation
}

/// Says what there is of an item. The calls of a function, and the loop over the values of a type, go to the end of `all`.
fn add_calls(
    tcx: TyCtxt<'_>,
    calls: &Calls<'_>,
    named: &Named,
    all: &mut Vec<Alternatives>,
) -> Found {
    if let Some(problem) = &named.problem {
        return Found::Nothing(problem.clone());
    }
    if named.is_table {
        let entries = calls.entries(named);
        return Found::Table(entries.map(|entries| entries.map(|entries| all.push(entries))));
    }
    let Some(id) = function_of(tcx, named.target) else {
        return Found::Nothing("scripts only get functions".to_owned());
    };
    match calls.of(id, &named.path, named.through) {
        Ok(alternatives) => {
            let count = alternatives.len();
            all.extend(alternatives);
            Found::Calls(count)
        }
        Err(reason) => Found::Nothing(reason),
    }
}

/// The function that a script would call for the item: itself, or what makes a variant.
fn function_of(tcx: TyCtxt<'_>, target: Target) -> Option<DefId> {
    match target {
        Target::Defined(id) if tcx.def_kind(id).is_fn_like() => Some(id),
        Target::Defined(id) => constructor(tcx, id),
        Target::Primitive(_) => None,
    }
}

/// The function that makes a variant, if its fields have no names.
fn constructor(tcx: TyCtxt<'_>, id: DefId) -> Option<DefId> {
    if tcx.def_kind(id) != DefKind::Variant {
        return None;
    }
    match tcx.adt_def(tcx.parent(id)).variant_with_id(id).ctor {
        Some((CtorKind::Fn, constructor)) => Some(constructor),
        _ => None,
    }
}

/// A crate that the source names.
fn find_crate(tcx: TyCtxt<'_>, name: &str) -> Result<CrateNum, String> {
    let mut items = tcx.hir_crate_items(()).free_items();
    let found = items.find_map(|item| {
        let id = item.owner_id.def_id;
        tcx.extern_mod_stmt_cnum(id)
            .filter(|_| tcx.item_name(id.to_def_id()).as_str() == name)
    });
    found.ok_or_else(|| format!("rustc has not loaded the crate `{name}`"))
}
