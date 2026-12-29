//! Has rustc build the bindings together, down to machine code. Only that shows whether a path works in Rust
//! source, whether a `const { assert!(..) }` holds, whether `luau-vm` takes the binding, and whether all of
//! them can be in one program.

use std::{collections::BTreeMap, error::Error};

use rustc_hir::def_id::DefPathHash;

use crate::{
    bindings::LINT_ATTRIBUTE,
    plan::Binding,
    rustc::Rustc,
    source::{Alternatives, Host, native_module_without_calls},
};

/// For each call the binding that rustc accepts, or what it says against the last one. With `native_host`, rustc also builds the
/// sources for a native module, and each binding that it refuses there says so.
pub fn build(
    rustc: &Rustc<'_>,
    crates: &str,
    calls: Vec<Alternatives>,
    native_host: Option<Host>,
) -> Result<Vec<Result<Binding, String>>, Box<dyn Error>> {
    let builder = Builder {
        rustc,
        preamble: format!("{LINT_ATTRIBUTE}\n{crates}\n"),
        to_build: BindingToBuild::of,
    };
    builder.check_without_calls(BindingToBuild::new("|| {}", false, None))?;
    let mut calls: Vec<_> = calls.into_iter().map(Ok).collect();
    builder.settle(&[], &mut calls)?;
    if let Some(host) = native_host {
        let mut builder = Builder {
            to_build: BindingToBuild::of_native,
            ..builder
        };
        builder.check_native_module(host)?;
        builder.settle_native(&mut calls)?;
    }
    let bindings = calls.into_iter().map(|call| call.map(|call| call.best));
    Ok(bindings.collect())
}

/// What is left to try for a call, or what rustc says against the last binding.
type Attempt = Result<Alternatives, String>;

/// A binding for a build, in which rustc can still refuse it.
#[derive(Clone)]
struct BindingToBuild {
    /// What gives it to `vm`, or makes it.
    expression: String,
    /// The function that it calls, if any.
    function: Option<DefPathHash>,
}

impl BindingToBuild {
    fn new(source: &str, is_async: bool, function: Option<DefPathHash>) -> Self {
        let offer = if is_async { "offer_async" } else { "offer" };
        Self {
            expression: format!("vm.{offer}(c\"\", {source})"),
            function,
        }
    }

    /// The source of the call is the one for a native module.
    fn of_native(call: &Alternatives) -> Self {
        Self {
            expression: format!(
                "::neoc_module::Module::new().function(\"\", {})",
                call.best.source
            ),
            function: call.function,
        }
    }

    fn of(call: &Alternatives) -> Self {
        let source = &call.best.source;
        if call.function.is_some() {
            return Self::new(source, call.best.is_async, call.function);
        }
        Self {
            expression: source.clone(),
            function: None,
        }
    }
}

struct Builder<'a> {
    rustc: &'a Rustc<'a>,
    /// What comes before the bindings, in lines of its own.
    preamble: String,
    /// What makes of a call what rustc is to build.
    to_build: fn(&Alternatives) -> BindingToBuild,
}

struct BindingError {
    /// Where in the build the binding is that it is about, if rustc says it.
    place: Option<usize>,
    message: String,
}

impl Builder<'_> {
    /// Fails for what rustc says against a binding without any call, which none of the calls can be the reason for.
    fn check_without_calls(&self, binding: BindingToBuild) -> Result<(), Box<dyn Error>> {
        match self.errors(&[binding])?.into_iter().next() {
            Some(error) => Err(error.message.into()),
            None => Ok(()),
        }
    }

    /// Fails if `neoc-module` lacks what the sources for a native module use. From then on, each build of one has the type
    /// that objects are of, for any value. Which types the library has is only known once rustc has settled the calls, and
    /// [`NativePlan::build_source`](crate::NativePlan) builds it with those.
    fn check_native_module(&mut self, host: Host) -> Result<(), Box<dyn Error>> {
        let without_calls = || BindingToBuild {
            expression: native_module_without_calls(host),
            function: None,
        };
        self.check_without_calls(without_calls())?;
        let held = host.held("T");
        self.preamble += &format!(
            "struct {held}(T);\n\
             impl<T: 'static> ::neoc_module::ScriptObject for {held} {{ const NAME: &'static str = \"\"; }}\n"
        );
        self.check_without_calls(without_calls())
    }

    /// Settles the sources for a native module of the calls that rustc has accepted.
    fn settle_native(&self, calls: &mut [Attempt]) -> Result<(), Box<dyn Error>> {
        let with_native = calls.iter().enumerate().filter_map(|(place, call)| {
            let call = call.as_ref().ok()?;
            let source = call.best.native.as_ref()?.as_ref().ok()?.clone();
            let native = Alternatives {
                function: call.function,
                best: Binding {
                    source,
                    ..call.best.clone()
                },
                otherwise: None,
            };
            Some((place, Ok(native)))
        });
        let (places, mut natives): (Vec<_>, Vec<_>) = with_native.unzip();
        self.settle(&[], &mut natives)?;
        for (place, native) in places.into_iter().zip(natives) {
            if let (Err(message), Ok(call)) = (native, &mut calls[place]) {
                call.best.native = Some(Err(format!("rustc refuses it: {message}")));
            }
        }
        Ok(())
    }

    /// Tries the bindings until rustc accepts all that are left, in one build with those that it has accepted
    /// before. What it refuses can hide other errors.
    fn settle(
        &self,
        accepted: &[BindingToBuild],
        calls: &mut [Attempt],
    ) -> Result<(), Box<dyn Error>> {
        loop {
            let all = 0..calls.len();
            let left: Vec<_> = all.filter(|&index| calls[index].is_ok()).collect();
            if left.is_empty() {
                return Ok(());
            }
            let errors = self.errors(&[accepted, &self.best_of(calls)].concat())?;
            let Some(first) = errors.first().map(|error| error.message.clone()) else {
                return Ok(());
            };
            let mut refused = BTreeMap::new();
            for error in errors {
                let in_left = error
                    .place
                    .and_then(|place| place.checked_sub(accepted.len()));
                if let Some(&index) = in_left.and_then(|place| left.get(place)) {
                    refused.entry(index).or_insert(error.message);
                }
            }
            if refused.is_empty() {
                let &[only] = &left[..] else {
                    return self.settle_by_halves(accepted, calls);
                };
                refused.insert(only, first);
            }
            for (index, message) in refused {
                refuse(&mut calls[index], message);
            }
        }
    }

    /// For an error from deep inside the crate, rustc does not say which binding leads there. To find one takes
    /// several builds, so seconds among hundreds of bindings, but few crates have any.
    ///
    /// Some bindings are only in the way of each other, such as two that bring the same label of an `asm!`.
    /// The later one is refused, because the second half is built with what is accepted of the first one.
    fn settle_by_halves(
        &self,
        accepted: &[BindingToBuild],
        calls: &mut [Attempt],
    ) -> Result<(), Box<dyn Error>> {
        let (one, other) = calls.split_at_mut(calls.len() / 2);
        self.settle(accepted, one)?;
        self.settle(&[accepted, &self.best_of(one)].concat(), other)
    }

    /// The bindings to try next, without the calls that have none left.
    fn best_of(&self, calls: &[Attempt]) -> Vec<BindingToBuild> {
        let left = calls.iter().flatten();
        left.map(self.to_build).collect()
    }

    fn errors(&self, bindings: &[BindingToBuild]) -> Result<Vec<BindingError>, Box<dyn Error>> {
        let offers = bindings.iter().enumerate().map(|(place, binding)| {
            format!(
                "pub fn offer_{place}(vm: &mut luau_vm::Vm) {{ let _ = {}; }}\n",
                binding.expression
            )
        });
        let source = self.preamble.clone() + &offers.collect::<String>();
        let functions: Vec<_> = bindings.iter().map(|binding| binding.function).collect();
        // After the preamble, each binding has one line.
        let preamble_lines = self.preamble.lines().count();
        let errors = self.rustc.build(source, &functions)?.into_iter();
        let errors = errors.map(|error| BindingError {
            place: error.line.and_then(|line| line.checked_sub(preamble_lines)),
            message: error.message,
        });
        Ok(errors.collect())
    }
}

/// Goes on to the alternative, or keeps what rustc says if there is none.
fn refuse(call: &mut Attempt, message: String) {
    if let Ok(call) = call
        && let Some(otherwise) = call.otherwise.take()
    {
        call.best = otherwise;
    } else {
        *call = Err(message);
    }
}
