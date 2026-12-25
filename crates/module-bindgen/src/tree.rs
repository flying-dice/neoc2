//! The names of a plan as scripts find them: tables with functions and other tables in them.

use std::collections::BTreeMap;

use crate::{
    plan::{Answer, Binding, HeldType, Offer, Plan, names_in},
    systems::{Systems, restriction},
};

/// Of the files that are printed from it.
pub const INDENTATION: &str = "    ";
const NOTHING_INSIDE: &str = "scripts can use nothing in it";

/// What scripts find under a name: a function or a table. It can be one on some systems and the other elsewhere.
#[derive(Default)]
pub struct Entry<'a> {
    pub documentation: &'a str,
    /// Systems can have different bindings.
    pub functions: Vec<(Systems, &'a [Binding])>,
    pub members: BTreeMap<&'a str, Entry<'a>>,
    /// The type that this table belongs to, if scripts can hold values of it, with the systems where
    /// a function has them. Elsewhere it can be a module.
    pub held_type: Option<(&'a HeldType, Systems)>,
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
    pub(crate) fn root(&self) -> Entry<'_> {
        let mut root = Entry::default();
        for item in &self.items {
            let mut names = item.names();
            // Of a type without a name, a script cannot even ask for what is inside.
            if names.next() != Some(&self.crate_name) {
                continue;
            }
            let entry = names.fold(&mut root, |entry, name| {
                entry.members.entry(name).or_default()
            });
            entry.exists_on.extend(item.systems.iter().cloned());
            match &item.answer {
                Answer::Offered(offer) => {
                    entry.documentation = &item.documentation;
                    if let Offer::Function(bindings) = offer {
                        entry.functions.push((item.systems.clone(), bindings));
                    }
                }
                Answer::NotAvailable(reason) => entry.not_available.push((&item.systems, reason)),
            }
        }
        root.find_where_offered();
        // Without anything for scripts, the table of the crate is empty, but there.
        root.table_on = self.systems.clone();
        root.offered_on = self.systems.clone();
        for (of, systems) in self.held_types() {
            if let Some(mut names) = names_inside(&self.crate_name, &of.path)
                && let Some(entry) =
                    names.try_fold(&mut root, |entry, name| entry.members.get_mut(name))
            {
                entry.held_type = Some((of, systems));
            }
        }
        root
    }
}

/// Those of a path after the name of the crate, if it leads into this one.
fn names_inside<'a>(crate_name: &str, path: &'a str) -> Option<impl Iterator<Item = &'a str>> {
    let mut names = names_in(path);
    (names.next() == Some(crate_name)).then_some(names)
}

impl<'a> Entry<'a> {
    /// The entry of a path. `self` must be the table of the crate.
    pub fn find(&self, crate_name: &str, path: &str) -> Option<&Self> {
        names_inside(crate_name, path)?.try_fold(self, |entry, name| entry.members.get(name))
    }

    fn find_where_offered(&mut self) {
        for entry in self.members.values_mut() {
            entry.find_where_offered();
            self.table_on.extend(entry.offered_on.iter().cloned());
        }
        let of_functions = self.functions.iter().flat_map(|(systems, _)| systems);
        self.offered_on = of_functions.chain(&self.table_on).cloned().collect();
    }

    /// What scripts find there on these systems.
    pub fn only_on(&self, on: &Systems) -> Self {
        let functions = self.functions.iter().map(|(systems, bindings)| {
            let systems: Systems = systems.intersection(on).cloned().collect();
            (systems, *bindings)
        });
        let members = self.members.iter();
        let mut restricted = Self {
            documentation: self.documentation,
            functions: functions.filter(|(on, _)| !on.is_empty()).collect(),
            members: members
                .map(|(name, one)| (*name, one.only_on(on)))
                .collect(),
            held_type: self.held_type.clone(),
            exists_on: self.exists_on.intersection(on).cloned().collect(),
            not_available: self.not_available.clone(),
            ..Self::default()
        };
        restricted.find_where_offered();
        restricted
    }

    /// Whether it is that of a type that scripts can hold, wherever it is a table, and not also a module elsewhere.
    pub fn is_always_of_held_type(&self) -> bool {
        let held_on = self.held_type.as_ref().map(|(_, systems)| systems);
        held_on.is_some_and(|held_on| self.table_on.is_subset(held_on))
    }

    pub fn is_table(&self) -> bool {
        !self.table_on.is_empty()
    }

    pub fn offered(&self) -> impl Iterator<Item = (&'a str, &Self)> {
        let all = self.members.iter().map(|(name, entry)| (*name, entry));
        all.filter(|(_, entry)| !entry.offered_on.is_empty())
    }

    /// The names in this table that scripts do not get, by the reason and the systems where it holds.
    pub fn refused(&self) -> BTreeMap<(String, Systems), Vec<&'a str>> {
        let mut refused: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (name, entry) in &self.members {
            for refusal in entry.refusals(&self.table_on) {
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
            } else if !self.offered_on.is_empty()
                && let Some(restriction) = restriction(&self.offered_on, on)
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
