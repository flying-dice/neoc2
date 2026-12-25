//! Runs rustc in this process, on source that is only in memory. Also has what the other modules use while it
//! runs: types and bounds as text, and questions to the trait solver.

use std::{
    error::Error,
    io, mem,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use rustc_driver::{Callbacks, Compilation, catch_fatal_errors, run_compiler};
use rustc_errors::{DiagInner, emitter::Emitter, formatting::format_diag_messages};
use rustc_feature::UnstableFeatures;
use rustc_hir::{
    Expr, ExprKind,
    def::{DefKind, Namespace},
    def_id::DefPathHash,
    intravisit::{self, Visitor},
};
use rustc_infer::infer::{InferCtxt, TyCtxtInferExt};
use rustc_interface::interface::{Compiler, Config};
use rustc_lint_defs::Level;
use rustc_middle::hir::nested_filter::OnlyBodies;
use rustc_middle::ty::{
    TyCtxt, TypeckResults, TypingMode,
    print::{FmtPrinter, Print},
};
use rustc_session::config::{Input, OutputType, OutputTypes};
use rustc_span::{FileName, edition::Edition, source_map::SourceMap};
use rustc_structures::CrateType;

const SOURCE: &str = "the bindgen's source";

/// So many letters of a type are enough for a person who reads a reason.
const LONGEST_TYPE: usize = 200;

/// A type or a bound as in rustc's messages, which leave out the inside of a very long one.
pub fn short<'tcx>(
    tcx: TyCtxt<'tcx>,
    of: impl Copy + for<'a> Print<FmtPrinter<'a, 'tcx>>,
) -> String {
    tcx.string_with_limit(of, LONGEST_TYPE, Namespace::TypeNS)
}

/// Asks the trait solver. `None` if rustc gives up with a fatal error, as on a bound without an end.
pub fn solve<'tcx, T>(tcx: TyCtxt<'tcx>, ask: impl FnOnce(&InferCtxt<'tcx>) -> T) -> Option<T> {
    catch_fatal_errors(|| ask(&tcx.infer_ctxt().build(TypingMode::non_body_analysis()))).ok()
}

/// What rustc says against the source.
pub struct Refusal {
    /// Counted from 0. `None` if it is about something else.
    pub line: Option<usize>,
    pub message: String,
}

pub struct Rustc<'a> {
    /// They tell rustc where the crates are.
    pub arguments: &'a [String],
}

impl Rustc<'_> {
    /// What `look` finds out about these crates, for which there is an `extern crate` each.
    pub fn analyze<T: Send>(
        &self,
        crates: &str,
        mut look: impl FnMut(TyCtxt<'_>) -> T + Send,
    ) -> Result<T, Box<dyn Error>> {
        let mut found = None;
        // Otherwise rustc adds `std` or `core` in front, and takes any crate that the package calls so.
        let source = format!("#![feature(no_core)] #![no_core] {crates}");
        let refusals = self.run(source, UnstableFeatures::Allow, |tcx| {
            if tcx.dcx().has_errors().is_none() {
                found = Some(look(tcx));
                // rustc shortens the types that it prints, and insists that this is for a message.
                tcx.dcx().note("the crates are read");
            }
            Compilation::Stop
        })?;
        let refused = refusals.into_iter().next().map(|refusal| refusal.message);
        found.ok_or_else(|| {
            refused
                .unwrap_or("rustc has read no crate, because of its arguments".to_owned())
                .into()
        })
    }

    /// Builds the source as far as it goes without a linker, and gives what rustc refuses. The source has a public function
    /// for each of `expected_functions`, in this order, which must name the one given there. A path can lead to another one that has
    /// the same types.
    pub fn build(
        &self,
        source: String,
        expected_functions: &[Option<DefPathHash>],
    ) -> Result<Vec<Refusal>, Box<dyn Error>> {
        let mut is_checked = false;
        // As stable Rust builds the bindings, whatever `RUSTC_BOOTSTRAP` says.
        let refusals = self.run(source, UnstableFeatures::Disallow, |tcx| {
            is_checked = true;
            check_paths(tcx, expected_functions);
            Compilation::Continue
        })?;
        if refusals.is_empty() && !is_checked {
            return Err("rustc has built nothing, because of its arguments".into());
        }
        Ok(refusals)
    }

    fn run(
        &self,
        source: String,
        unstable_features: UnstableFeatures,
        after_analysis: impl FnMut(TyCtxt<'_>) -> Compilation + Send,
    ) -> io::Result<Vec<Refusal>> {
        let folder = tempfile::tempdir()?;
        let refusals = Arc::default();
        let mut run = Run {
            source,
            unstable_features,
            output: folder.path(),
            refusals: Arc::clone(&refusals),
            after_analysis,
        };
        // The first is the name of the program, and the last one that of a file that rustc never reads.
        let mut arguments = vec!["rustc".to_owned()];
        arguments.extend_from_slice(self.arguments);
        arguments.push(SOURCE.to_owned());
        let result = catch_fatal_errors(|| run_compiler(&arguments, &mut run));
        let mut refusals = mem::take(&mut *lock(&refusals));
        if result.is_err() && refusals.is_empty() {
            // rustc has already printed why.
            refusals.push(Refusal {
                line: None,
                message: "rustc cannot work with its arguments".to_owned(),
            });
        }
        Ok(refusals)
    }
}

/// Refuses a function of the source without a path to the one expected for it. Both are in the same order.
fn check_paths(tcx: TyCtxt<'_>, expected_functions: &[Option<DefPathHash>]) {
    let functions = tcx.hir_crate_items(()).free_items();
    let functions = functions.map(|item| item.owner_id.def_id);
    let functions = functions.filter(|&id| tcx.def_kind(id) == DefKind::Fn);
    for (id, expected) in functions.zip(expected_functions) {
        // Also for one without an expected function: this is where rustc finds its errors.
        let types = tcx.typeck(id);
        let Some(expected) = *expected else { continue };
        let mut search = PathSearch {
            tcx,
            types,
            expected,
            is_found: false,
        };
        search.visit_body(tcx.hir_body_owned_by(id));
        // rustc has refused a function with errors already.
        if types.tainted_by_errors.is_none() && !search.is_found {
            let message = "its path leads to another item";
            tcx.dcx().span_err(tcx.def_span(id), message);
        }
    }
}

/// Finds out whether a path in a function leads to what is expected, also in its closures.
struct PathSearch<'tcx> {
    tcx: TyCtxt<'tcx>,
    types: &'tcx TypeckResults<'tcx>,
    expected: DefPathHash,
    is_found: bool,
}

impl<'tcx> Visitor<'tcx> for PathSearch<'tcx> {
    type NestedFilter = OnlyBodies;

    fn maybe_tcx(&mut self) -> TyCtxt<'tcx> {
        self.tcx
    }

    fn visit_expr(&mut self, expression: &'tcx Expr<'tcx>) {
        if let ExprKind::Path(path) = &expression.kind
            && let Some(id) = self.types.qpath_res(path, expression.hir_id).opt_def_id()
        {
            self.is_found |= self.tcx.def_path_hash(id) == self.expected;
        }
        intravisit::walk_expr(self, expression);
    }
}

struct Run<'a, F> {
    source: String,
    unstable_features: UnstableFeatures,
    output: &'a Path,
    refusals: Arc<Mutex<Vec<Refusal>>>,
    after_analysis: F,
}

impl<F: FnMut(TyCtxt<'_>) -> Compilation + Send> Callbacks for Run<'_, F> {
    fn config(&mut self, config: &mut Config) {
        config.input = Input::Str {
            name: FileName::Custom(SOURCE.to_owned()),
            input: mem::take(&mut self.source),
        };
        config.opts.unstable_features = self.unstable_features;
        config.output_file = None;
        config.output_dir = Some(self.output.to_owned());
        config.opts.output_types = OutputTypes::new(&[(OutputType::Object, None)]);
        // In one unit, all that can clash does. With several, that would change with how rustc splits the code.
        config.opts.cli_forced_codegen_units = Some(1);
        // For an rlib, rustc compiles all that is public. For a staticlib, it looks for whole crates, and not
        // only for their metadata. It also refuses crates that panic in another way than our source. There are
        // none: cargo builds all crates of a package for one way, and `luau-vm` only compiles for ours,
        // `panic = "unwind"`.
        config.opts.crate_types = vec![CrateType::Rlib, CrateType::StaticLib];
        config.opts.edition = Edition::Edition2024;
        config.opts.lint_cap = Some(Level::Allow);
        // rustc shortens a type to half of this. The whole one goes to a file in the folder.
        config.opts.diagnostic_width = Some(2 * LONGEST_TYPE);
        // It leaves out the path of a type whose name nothing else has.
        config.opts.trimmed_def_paths = true;
        let refusals = Arc::clone(&self.refusals);
        config.psess_created = Some(Box::new(|session| {
            let source_map = session.clone_source_map();
            session.dcx().set_emitter(Box::new(Listener {
                source_map,
                refusals,
            }));
        }));
    }

    fn after_analysis(&mut self, _: &Compiler, tcx: TyCtxt<'_>) -> Compilation {
        (self.after_analysis)(tcx)
    }
}

/// Keeps what rustc would print.
struct Listener {
    source_map: Arc<SourceMap>,
    refusals: Arc<Mutex<Vec<Refusal>>>,
}

impl Emitter for Listener {
    fn emit_diagnostic(&mut self, diagnostic: DiagInner) {
        let span = diagnostic
            .span
            .primary_span()
            .map(|span| span.source_callsite());
        let place = span.map(|span| self.source_map.lookup_char_pos(span.lo()));
        let own = place.filter(|place| place.file.name == FileName::Custom(SOURCE.to_owned()));
        let line = own.map(|place| place.line - 1);
        let mut refusals = lock(&self.refusals);
        if diagnostic.is_error() {
            let message = format_diag_messages(&diagnostic.messages, &diagnostic.args);
            // A message can have several lines, but a reason is a part of one.
            let message = message.split_whitespace().collect::<Vec<_>>().join(" ");
            refusals.push(Refusal { line, message });
        } else if let Some(last) = refusals.last_mut() {
            // A note after an error in a generic function says which call of it was compiled.
            last.line = last.line.or(line);
        }
    }

    fn source_map(&self) -> Option<&SourceMap> {
        Some(&self.source_map)
    }
}

/// Also after a panic, what is in the list is whole: a refusal is made before it gets there.
fn lock(refusals: &Mutex<Vec<Refusal>>) -> std::sync::MutexGuard<'_, Vec<Refusal>> {
    refusals.lock().unwrap_or_else(PoisonError::into_inner)
}
