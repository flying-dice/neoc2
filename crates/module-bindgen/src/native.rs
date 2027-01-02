//! What a native module for `neoc` gets of a plan. Its interface carries less than `luau-vm` does:
//! `neoc_module::interface` says what.

use std::{collections::BTreeSet, error::Error, slice};

use crate::{
    LeftOut,
    build::native_bindings,
    plan::{Answer, Binding, Item, Loop, Missing, Needs, NotNative, Offer, Plan},
    rustc::Rustc,
    source::Host,
};

/// What rustc calls the items that are functions, also if scripts cannot have them.
const KINDS_OF_FUNCTIONS: [&str; 3] = ["function", "method", "associated function"];

/// What a native module can have on one system, before the package's selection of what to leave out. Whether an entry
/// of it leaves a doubt is only known with all systems, so only [`NativePlan::merge`] takes the selection from them.
#[derive(Clone)]
pub struct SystemPlan(pub(crate) Plan);

/// The plan of a native module: that of the crate, without what the module cannot have, and with the reasons.
pub struct NativePlan {
    plan: Plan,
}

impl NativePlan {
    /// The name of the file with the report.
    pub const REPORT: &str = "native.md";

    /// One module for all of these systems, without what `left_out` names, as [`Plan::merge`] does it.
    ///
    /// Fails too if `left_out` leaves a doubt about what to take from one of the systems, as after a mistake or a new
    /// version of the crate.
    pub fn merge(
        plans: impl IntoIterator<Item = SystemPlan>,
        left_out: &LeftOut,
    ) -> Result<Self, String> {
        let mut plans: Vec<_> = plans.into_iter().map(|plan| plan.0).collect();
        left_out.take_from(&mut plans)?;
        let plan = Plan::merge(plans.into_iter().map(without_what_it_cannot_have))?;
        Ok(Self { plan })
    }

    /// Has rustc build the source of the library as a whole, for the system that the arguments say. Each function has been
    /// built already, but not the file around them, such as whether it finds the crate by its name.
    pub fn build_source(&self, rustc_arguments: &[String]) -> Result<(), Box<dyn Error>> {
        let rustc = Rustc {
            arguments: rustc_arguments,
        };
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
            (Self::REPORT, format!("{}\n{}", self.plan, self.gaps())),
        ]
    }

    /// The files for an author's library, to which [`neoc_module::module`](../neoc_module/attr.module.html) adds the author's functions: a module of its
    /// source, the types with places for more, and the report.
    pub fn parts(&self) -> [(&'static str, String); 3] {
        let [_, _, report] = self.files();
        [
            ("bindings.rs", self.plan.part_of_library()),
            ("native.parts", self.plan.types_for_additions()),
            report,
        ]
    }

    /// The part of the report that lists each signature that the bindings have and the native module has not.
    pub fn gaps(&self) -> String {
        self.plan.gaps()
    }

    pub fn offered_functions(&self) -> usize {
        self.paths_of(is_offered_function).len()
    }

    /// Those that the module does not have on any system.
    pub fn left_out_functions(&self) -> usize {
        let is_function =
            |item: &Item| KINDS_OF_FUNCTIONS.contains(&item.kind) || !item.missing.is_empty();
        let offered = self.paths_of(is_offered_function);
        self.paths_of(is_function).difference(&offered).count()
    }

    /// Each system can have an item of its own for a path.
    fn paths_of(&self, is_wanted: impl Fn(&Item) -> bool) -> BTreeSet<&str> {
        let items = self.plan.items.iter().filter(|item| is_wanted(item));
        items.map(|item| &*item.path).collect()
    }
}

/// The plan must have the sources for a native module.
fn without_what_it_cannot_have(mut plan: Plan) -> Plan {
    for item in &mut plan.items {
        item.missing = missing(&item.answer);
        item.answer = native_answer(&item.answer);
    }
    drop_loops_without_values(&mut plan);
    leave_out_empty_tables(&mut plan);
    plan
}

fn is_offered_function(item: &Item) -> bool {
    matches!(item.answer, Answer::Offered(Offer::Function(_)))
}

fn native_answer(answer: &Answer) -> Answer {
    match answer {
        Answer::Offered(Offer::Function(bindings)) => {
            let offered = native_bindings(bindings);
            if offered.is_empty() {
                // Of a function that the package leaves out, one signature that the module could have had is enough
                // to not say that it could not be offered anyway. Its reason is the shortest.
                let against = bindings.iter().filter_map(obstacle).min_by_key(|against| {
                    let is_left_out = against.needs == Some(Needs::LeftOut);
                    is_left_out.then_some(against.reason.len())
                });
                Answer::NotAvailable(against.expect("a function has bindings").reason.clone())
            } else {
                Answer::Offered(Offer::Function(offered))
            }
        }
        Answer::Offered(Offer::Table(Some(Loop::Offered(entries)))) => {
            let entries = match native_bindings(slice::from_ref(&**entries)).pop() {
                Some(native) => Loop::Offered(Box::new(native)),
                None => {
                    let against = obstacle(entries).expect("a loop without a source has a reason");
                    Loop::NotAvailable(against.reason.clone())
                }
            };
            Answer::Offered(Offer::Table(Some(entries)))
        }
        other => other.clone(),
    }
}

/// A native module can have fewer functions than the bindings, and so no value of a type that they loop over. The reasons
/// against a loop stay in the report.
fn drop_loops_without_values(plan: &mut Plan) {
    let refused: Vec<_> = plan
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            matches!(
                item.answer,
                Answer::Offered(Offer::Table(Some(Loop::NotAvailable(_))))
            )
        })
        .map(|(place, item)| (place, item.answer.clone()))
        .collect();
    plan.drop_useless_loops();
    for (place, answer) in refused {
        plan.items[place].answer = answer;
    }
}

/// Why a native module cannot have this binding, if it cannot.
fn obstacle(binding: &Binding) -> Option<&NotNative> {
    let source = binding.native.as_ref();
    let source = source.expect("a native plan is made from one with these sources");
    source.as_ref().err()
}

/// The signatures that the bindings have and a native module does not, also if it has none of the function.
fn missing(answer: &Answer) -> Vec<Missing> {
    let Answer::Offered(Offer::Function(bindings)) = answer else {
        return Vec::new();
    };
    let missing = bindings.iter().filter_map(|binding| {
        let against = obstacle(binding)?;
        Some(Missing {
            signature: binding.to_string(),
            reason: against.reason.clone(),
            needs: needs(binding, against),
        })
    });
    missing.collect()
}

fn needs(binding: &Binding, against: &NotNative) -> Needs {
    against.needs.unwrap_or_else(|| {
        if binding.types().any(|of| of.luau.has_any_value()) {
            Needs::AnyValue
        } else {
            Needs::Other
        }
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
        let mut reason = reason.to_owned();
        // Or else nothing would say why there is no loop.
        if let Answer::Offered(Offer::Table(Some(Loop::NotAvailable(against)))) = &item.answer {
            reason += &format!(". Without loops over a value: {against}");
        }
        (place, reason)
    });
    let empty: Vec<_> = empty.collect();
    for (place, reason) in empty {
        plan.items[place].answer = Answer::NotAvailable(reason);
    }
}
