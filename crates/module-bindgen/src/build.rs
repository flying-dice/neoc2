//! Has rustc build every binding. Only that shows whether a path works in Rust source, whether a
//! `const { assert!(..) }` holds, and whether `luau-vm` takes the binding.

use std::{collections::BTreeMap, error::Error};

use crate::{plan::Binding, rustc::Rustc, source::Alternatives};

/// For each call the binding that rustc accepts, or what it says against the last one.
pub fn build(
    rustc: &Rustc<'_>,
    crates: &str,
    calls: Vec<Alternatives>,
) -> Result<Vec<Result<Binding, String>>, Box<dyn Error>> {
    let builder = Builder {
        rustc,
        preamble: format!("{crates}\n"),
    };
    if let Some(error) = builder.errors(&["|| {}"])?.into_iter().next() {
        // None of the calls can be the reason.
        return Err(error.message.into());
    }
    let mut calls: Vec<_> = calls.into_iter().map(Ok).collect();
    builder.settle(&[], &mut calls)?;
    let bindings = calls.into_iter().map(|call| call.map(|call| call.best));
    Ok(bindings.collect())
}

/// What is left to try for a call, or what rustc says against the last binding.
type Call = Result<Alternatives, String>;

struct Builder<'a> {
    rustc: &'a Rustc<'a>,
    /// What comes before the bindings, in lines of its own.
    preamble: String,
}

struct BindingError {
    /// Where in the build the binding is that it is about, if rustc says it.
    place: Option<usize>,
    message: String,
}

impl Builder<'_> {
    /// Tries the bindings until rustc accepts all that are left, in one build with those that it has accepted
    /// before. What it refuses can hide other errors.
    fn settle(&self, accepted: &[&str], calls: &mut [Call]) -> Result<(), Box<dyn Error>> {
        loop {
            let all = 0..calls.len();
            let left: Vec<_> = all.filter(|&call| calls[call].is_ok()).collect();
            if left.is_empty() {
                return Ok(());
            }
            let errors = self.errors(&[accepted, &sources(calls)].concat())?;
            let Some(first) = errors.first().map(|error| error.message.clone()) else {
                return Ok(());
            };
            let mut refused = BTreeMap::new();
            for error in errors {
                let in_left = error
                    .place
                    .and_then(|place| place.checked_sub(accepted.len()));
                if let Some(&call) = in_left.and_then(|place| left.get(place)) {
                    refused.entry(call).or_insert(error.message);
                }
            }
            if refused.is_empty() {
                let &[only] = &left[..] else {
                    return self.settle_by_halves(accepted, calls);
                };
                refused.insert(only, first);
            }
            for (call, message) in refused {
                refuse(&mut calls[call], message);
            }
        }
    }

    /// For an error from deep inside the crate, rustc does not say which binding leads there.
    ///
    /// Some bindings are only in the way of each other, such as two that bring the same label of an `asm!`.
    /// The later one is refused, because the second half is built with what is accepted of the first one.
    fn settle_by_halves(
        &self,
        accepted: &[&str],
        calls: &mut [Call],
    ) -> Result<(), Box<dyn Error>> {
        let (one, other) = calls.split_at_mut(calls.len() / 2);
        self.settle(accepted, one)?;
        self.settle(&[accepted, &sources(one)].concat(), other)
    }

    fn errors(&self, bindings: &[&str]) -> Result<Vec<BindingError>, Box<dyn Error>> {
        let offers = bindings.iter().enumerate().map(|(place, binding)| {
            format!(
                "pub fn offer_{place}(vm: &mut luau_vm::Vm) {{ let _ = vm.offer(c\"\", {binding}); }}\n"
            )
        });
        let source = self.preamble.clone() + &offers.collect::<String>();
        // After the preamble, each binding has one line.
        let preamble_lines = self.preamble.lines().count();
        let errors = self.rustc.build(source)?.into_iter();
        let errors = errors.map(|error| BindingError {
            place: error.line.and_then(|line| line.checked_sub(preamble_lines)),
            message: error.message,
        });
        Ok(errors.collect())
    }
}

/// The bindings to try next, without the calls that have none left.
fn sources(calls: &[Call]) -> Vec<&str> {
    let left = calls.iter().flatten();
    left.map(|call| &*call.best.source).collect()
}

fn refuse(call: &mut Call, message: String) {
    let next = call.as_mut().ok().and_then(|call| call.otherwise.take());
    *call = next.ok_or(message).map(|binding| Alternatives {
        best: binding,
        otherwise: None,
    });
}
