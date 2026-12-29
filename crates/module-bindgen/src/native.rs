//! What a native module for `neoc` gets of a plan. Its interface carries less than `luau-vm` does:
//! `neoc_module::interface` says what.

use std::error::Error;

use crate::{
    plan::{Answer, Binding, Item, Loop, Offer, Plan},
    rustc::Rustc,
    source::Host,
};

/// What rustc calls the items that are functions, also if scripts cannot have them.
const KINDS_OF_FUNCTIONS: [&str; 3] = ["function", "method", "associated function"];

/// The plan of a native module: that of the crate, without what the module cannot have, and with the reasons.
pub struct NativePlan {
    plan: Plan,
    left_out_functions: usize,
}

impl NativePlan {
    /// The name of the file with the report.
    pub const REPORT: &str = "native.md";

    /// The plan must have the sources for a native module.
    pub(crate) fn of(mut plan: Plan) -> Self {
        let mut left_out_functions = 0;
        for item in &mut plan.items {
            let is_function = matches!(item.answer, Answer::Offered(Offer::Function(_)))
                || KINDS_OF_FUNCTIONS.contains(&item.kind);
            item.answer = native_answer(&item.answer);
            if is_function && matches!(item.answer, Answer::NotAvailable(_)) {
                left_out_functions += 1;
            }
        }
        leave_out_empty_tables(&mut plan);
        Self {
            plan,
            left_out_functions,
        }
    }

    /// Has rustc build the source of the library as a whole. Each function has been built already, but not the file around
    /// them, such as whether it finds the crate by its name.
    pub(crate) fn build_source(&self, rustc: &Rustc<'_>) -> Result<(), Box<dyn Error>> {
        let refusals = rustc.build(self.plan.native_source(), &[])?;
        match refusals.into_iter().next() {
            Some(refusal) => {
                Err(format!("rustc refuses the native module: {}", refusal.message).into())
            }
            None => Ok(()),
        }
    }

    /// The names and contents of the files: the library's source, its types for Luau, and the report.
    pub fn files(&self) -> [(&'static str, String); 3] {
        [
            ("native.rs", self.plan.native_source()),
            (
                "native.luau",
                self.plan.types_for(Host::native(&self.plan.crate_name)),
            ),
            (Self::REPORT, self.plan.to_string()),
        ]
    }

    pub fn offered_functions(&self) -> usize {
        self.plan
            .items
            .iter()
            .filter(|item| is_offered_function(item))
            .count()
    }

    pub fn left_out_functions(&self) -> usize {
        self.left_out_functions
    }
}

fn is_offered_function(item: &Item) -> bool {
    matches!(item.answer, Answer::Offered(Offer::Function(_)))
}

fn native_answer(answer: &Answer) -> Answer {
    match answer {
        Answer::Offered(Offer::Function(bindings)) => match native_binding(bindings) {
            Ok(binding) => Answer::Offered(Offer::Function(vec![binding])),
            Err(reason) => Answer::NotAvailable(reason),
        },
        Answer::Offered(Offer::Table(Some(Loop::Offered(_)))) => {
            let reason = "a native module cannot loop over values".to_owned();
            Answer::Offered(Offer::Table(Some(Loop::NotAvailable(reason))))
        }
        other => other.clone(),
    }
}

/// The one binding of a function, with the source for a native module.
fn native_binding(bindings: &[Binding]) -> Result<Binding, String> {
    let [binding] = bindings else {
        return Err("a native module has one signature for each function".to_owned());
    };
    let source = binding.native.clone();
    let source = source.expect("a native plan is made from one with these sources")?;
    Ok(Binding {
        source,
        ..binding.clone()
    })
}

/// A table is only in the library if a function is somewhere in it. That of the crate is always there.
fn leave_out_empty_tables(plan: &mut Plan) {
    let root = plan.root();
    let is_empty_table = |item: &Item| {
        let entry = root.find(&plan.crate_name, &item.path);
        matches!(item.answer, Answer::Offered(Offer::Table(_)))
            && !entry.is_some_and(|entry| entry.is_table())
    };
    let items = plan.items.iter().enumerate();
    let empty = items.filter(|(_, item)| is_empty_table(item));
    let held_types = plan.held_types();
    let empty = empty.map(|(place, item)| {
        // The name is not there, but a function outside can take or give the values.
        let is_held = held_types.keys().any(|of| of.path == item.path);
        let reason = if is_held {
            "a native module has no function in it, but scripts can hold its values"
        } else {
            "a native module has no function in it"
        };
        (place, reason.to_owned())
    });
    let empty: Vec<_> = empty.collect();
    for (place, reason) in empty {
        plan.items[place].answer = Answer::NotAvailable(reason);
    }
}
