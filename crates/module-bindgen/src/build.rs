//! Has rustc build every binding. Only that shows whether a path works in Rust source, whether a
//! `const { assert!(..) }` holds, and whether `luau-vm` takes the binding.

use std::error::Error;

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
    if let Some(Some(message)) = builder.refusals(&["|| {}"])?.pop() {
        // None of the calls can be the reason.
        return Err(message.into());
    }
    let calls = calls.into_iter().map(|call| (call.best, call.otherwise));
    let (best, otherwise): (Vec<_>, Vec<_>) = calls.unzip();
    let mut answers = builder.answers(best)?;
    let refused = answers
        .iter_mut()
        .zip(otherwise)
        .filter(|(answer, _)| answer.is_err());
    let second_tries = refused.filter_map(|(answer, otherwise)| Some((answer, otherwise?)));
    let (to_replace, bindings): (Vec<_>, Vec<_>) = second_tries.unzip();
    for (answer, second) in to_replace.into_iter().zip(builder.answers(bindings)?) {
        *answer = second;
    }
    Ok(answers)
}

struct Builder<'a> {
    rustc: &'a Rustc<'a>,
    /// What comes before the bindings, in lines of its own.
    preamble: String,
}

struct BindingError {
    /// The place of the binding that it is about, among those that rustc got with it. Only if rustc says it.
    place_in_batch: Option<usize>,
    message: String,
}

impl Builder<'_> {
    fn answers(
        &self,
        bindings: Vec<Binding>,
    ) -> Result<Vec<Result<Binding, String>>, Box<dyn Error>> {
        let sources: Vec<_> = bindings.iter().map(|binding| &*binding.source).collect();
        let refusals = self.refusals(&sources)?;
        let answers = bindings.into_iter().zip(refusals);
        Ok(answers
            .map(|(binding, refusal)| refusal.map_or(Ok(binding), Err))
            .collect())
    }

    /// What rustc says against each of these expressions, if it does. What it refuses can hide other
    /// errors, so it is asked until it accepts all that are left.
    fn refusals(&self, bindings: &[&str]) -> Result<Vec<Option<String>>, Box<dyn Error>> {
        let mut refusals = vec![None; bindings.len()];
        loop {
            let places = 0..bindings.len();
            let left: Vec<_> = places.filter(|&place| refusals[place].is_none()).collect();
            if left.is_empty() {
                return Ok(refusals);
            }
            let sources: Vec<_> = left.iter().map(|&place| bindings[place]).collect();
            let errors = self.errors(&sources)?;
            let Some(first) = errors.first().map(|error| error.message.clone()) else {
                return Ok(refusals);
            };
            let mut is_placed = false;
            for error in errors {
                if let Some(&place) = error.place_in_batch.and_then(|place| left.get(place)) {
                    refusals[place].get_or_insert(error.message);
                    is_placed = true;
                }
            }
            if !is_placed {
                for (place, refusal) in left
                    .into_iter()
                    .zip(self.refusals_by_halves(&sources, first)?)
                {
                    refusals[place] = refusal;
                }
                return Ok(refusals);
            }
        }
    }

    /// Finds the refusals by asking for each half alone. This is for an error from deep inside the crate, for
    /// which rustc does not say which binding leads there.
    fn refusals_by_halves(
        &self,
        bindings: &[&str],
        error: String,
    ) -> Result<Vec<Option<String>>, Box<dyn Error>> {
        if bindings.len() < 2 {
            return Ok(vec![Some(error); bindings.len()]);
        }
        let (one, other) = bindings.split_at(bindings.len() / 2);
        Ok([self.refusals(one)?, self.refusals(other)?].concat())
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
            place_in_batch: error.line.and_then(|line| line.checked_sub(preamble_lines)),
            message: error.message,
        });
        Ok(errors.collect())
    }
}
