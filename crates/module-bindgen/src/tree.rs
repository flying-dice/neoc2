//! The names of a plan as scripts find them: tables with functions and other tables in them.

use std::collections::BTreeMap;

use crate::{
    plan::{Answer, Binding, Offer, Plan, names_in},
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
    pub functions: Vec<(&'a Systems, &'a [Binding])>,
    pub members: BTreeMap<&'a str, Entry<'a>>,
    /// If scripts hold values of this type, its path.
    pub object: Option<&'a str>,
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
                        entry.functions.push((&item.systems, bindings));
                    }
                }
                Answer::NotAvailable(reason) => entry.not_available.push((&item.systems, reason)),
            }
        }
        root.find_where_offered();
        // Without anything for scripts, the table of the crate is empty, but there.
        root.table_on = self.systems.clone();
        root.offered_on = self.systems.clone();
        for path in self.object_types() {
            if let Some(entry) = root.find_mut(&self.crate_name, path) {
                entry.object = Some(path);
            }
        }
        root
    }
}

impl<'a> Entry<'a> {
    /// The entry of a path. `self` must be the table of the crate.
    pub fn find(&self, crate_name: &str, path: &str) -> Option<&Self> {
        let mut names = names_in(path);
        if names.next() != Some(crate_name) {
            return None;
        }
        names.try_fold(self, |entry, name| entry.members.get(name))
    }

    /// `self` must be the table of the crate.
    fn find_mut(&mut self, crate_name: &str, path: &str) -> Option<&mut Self> {
        let mut names = names_in(path);
        if names.next() != Some(crate_name) {
            return None;
        }
        names.try_fold(self, |entry, name| entry.members.get_mut(name))
    }

    fn find_where_offered(&mut self) {
        for entry in self.members.values_mut() {
            entry.find_where_offered();
            self.table_on.extend(entry.offered_on.iter().cloned());
        }
        let of_functions = self.functions.iter().flat_map(|(systems, _)| *systems);
        self.offered_on = of_functions.chain(&self.table_on).cloned().collect();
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
