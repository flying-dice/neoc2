//! Has rustc build every binding. Only that shows whether a path works in Rust source, whether a
//! `const { assert!(..) }` holds, and whether `luau-vm` takes the binding.

use std::error::Error;

use crate::{
    LUAU_VM,
    plan::{AROUND_BINDINGS, Binding},
    rustc::{Refusal, Rustc},
    source::Alternatives,
};

/// For each call the binding that rustc accepts, or what it says against the last one.
pub fn build(
    rustc: &Rustc<'_>,
    crate_name: &str,
    crates: &str,
    calls: Vec<Alternatives>,
) -> Result<Vec<Result<Binding, String>>, Box<dyn Error>> {
    let builder = Builder {
        rustc,
        // The names of the crates are not in the way of what is in a module. Its own name is longer than
        // both, so it is none of them.
        before: format!("{crates}\npub mod {crate_name}_{LUAU_VM} {{\n{AROUND_BINDINGS}"),
    };
    if let Some(Some(message)) = builder.refusals(&["|| {}"])?.pop() {
        // None of the calls can be the reason.
        return Err(message.into());
    }
    let calls = calls.into_iter().map(|call| (call.best, call.otherwise));
    let (best, others): (Vec<_>, Vec<_>) = calls.unzip();
    let mut answers = builder.answers(best)?;
    let refused = answers
        .iter_mut()
        .zip(others)
        .filter(|(answer, _)| answer.is_err());
    let (refused, others): (Vec<_>, Vec<_>) = refused
        .filter_map(|(answer, other)| Some((answer, other?)))
        .unzip();
    for (answer, other) in refused.into_iter().zip(builder.answers(others)?) {
        *answer = other;
    }
    Ok(answers)
}

struct Builder<'a> {
    rustc: &'a Rustc<'a>,
    before: String,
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
            let sources: Vec<_> = left.iter().map(|&place| bindings[place]).collect();
            let errors = self.errors(&sources)?;
            let Some(first) = errors.first().map(|error| error.message.clone()) else {
                return Ok(refusals);
            };
            let mut is_placed = false;
            for error in errors {
                if let Some(&place) = error.line.and_then(|line| left.get(line)) {
                    refusals[place].get_or_insert(error.message);
                    is_placed = true;
                }
            }
            if !is_placed {
                for (place, refusal) in left.into_iter().zip(self.halves(&sources, first)?) {
                    refusals[place] = refusal;
                }
                return Ok(refusals);
            }
        }
    }

    /// The error comes from deep inside the crate, and rustc does not say which binding leads there.
    fn halves(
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

    /// rustc's errors. As line, each has the place of the binding that it is about, if rustc says it.
    fn errors(&self, bindings: &[&str]) -> Result<Vec<Refusal>, Box<dyn Error>> {
        let offers = bindings.iter().enumerate().map(|(place, binding)| {
            format!(
                "pub fn offer_{place}(vm: &mut luau_vm::Vm) {{ let _ = vm.offer(c\"\", {binding}); }}\n"
            )
        });
        let source = self.before.clone() + &offers.collect::<String>() + "}";
        let before = self.before.lines().count();
        let mut errors = self.rustc.build(source)?;
        for error in &mut errors {
            error.line = error.line.and_then(|line| line.checked_sub(before));
        }
        Ok(errors)
    }
}
