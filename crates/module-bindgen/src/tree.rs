//! The names of a plan as scripts find them: tables with functions and other tables in them.

use std::collections::BTreeMap;

use crate::{
    plan::{Answer, Binding, Offer, Plan},
    systems::{Systems, restriction},
};

const NOTHING_INSIDE: &str = "scripts can use nothing in it";

/// What scripts find under a name: a function or a table. It can be one on some systems and the other elsewhere.
#[derive(Default)]
pub struct Place<'a> {
    pub documentation: &'a str,
    /// Systems can have different bindings.
    pub functions: Vec<(&'a Systems, &'a [Binding])>,
    pub inside: BTreeMap<&'a str, Place<'a>>,
    /// Where it is a table with a function somewhere inside.
    pub table_on: Systems,
    /// Where it is any of the two.
    pub offered_on: Systems,
    /// Where the crate has the name.
    exists_on: Systems,
    not_available: Vec<(&'a Systems, &'a str)>,
}

impl Plan {
    /// The table of the crate.
    pub(crate) fn root(&self) -> Place<'_> {
        let mut root = Place::default();
        for item in &self.items {
            let mut names = item.names();
            // Of a type without a name, a script cannot even ask for what is inside.
            if names.next() != Some(&self.crate_name) {
                continue;
            }
            let place = names.fold(&mut root, |place, name| {
                place.inside.entry(name).or_default()
            });
            place.exists_on.extend(item.systems.iter().cloned());
            match &item.answer {
                Answer::Offered(offer) => {
                    place.documentation = &item.documentation;
                    if let Offer::Function(bindings) = offer {
                        place.functions.push((&item.systems, bindings));
                    }
                }
                Answer::NotAvailable(reason) => place.not_available.push((&item.systems, reason)),
            }
        }
        root.find_where_offered();
        // Without anything for scripts, the table of the crate is empty, but there.
        root.table_on = self.systems.clone();
        root.offered_on = self.systems.clone();
        root
    }
}

impl<'a> Place<'a> {
    fn find_where_offered(&mut self) {
        for place in self.inside.values_mut() {
            place.find_where_offered();
            self.table_on.extend(place.offered_on.iter().cloned());
        }
        let of_functions = self.functions.iter().flat_map(|(systems, _)| *systems);
        self.offered_on = of_functions.chain(&self.table_on).cloned().collect();
    }

    pub fn is_table(&self) -> bool {
        !self.table_on.is_empty()
    }

    pub fn offered(&self) -> impl Iterator<Item = (&'a str, &Self)> {
        let all = self.inside.iter().map(|(name, place)| (*name, place));
        all.filter(|(_, place)| !place.offered_on.is_empty())
    }

    /// The names in this table that scripts do not get, by the reason and the systems where it holds.
    pub fn refused(&self) -> BTreeMap<(String, Systems), Vec<&'a str>> {
        let mut refused: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (name, place) in &self.inside {
            for refusal in place.refusals(&self.table_on) {
                refused.entry(refusal).or_default().push(*name);
            }
        }
        refused
    }

    fn refusals(&self, on: &Systems) -> BTreeMap<String, Systems> {
        let mut refusals: BTreeMap<_, Systems> = BTreeMap::new();
        for system in on.difference(&self.offered_on) {
            // Items can share a path, such as a type and a macro. One reason is enough.
            let mut reasons = self.not_available.iter();
            let reason = reasons.find(|(systems, _)| systems.contains(system));
            let reason = if let Some((_, reason)) = reason {
                (*reason).to_owned()
            } else if self.exists_on.contains(system) {
                NOTHING_INSIDE.to_owned()
            } else if let Some(restriction) = restriction(&self.offered_on, on)
                && !self.offered_on.is_empty()
            {
                format!("scripts only get it {restriction}")
            } else {
                continue;
            };
            refusals.entry(reason).or_default().insert(system.clone());
        }
        refusals
    }
}
