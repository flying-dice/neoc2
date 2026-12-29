//! The names of a plan as scripts find them: tables with functions and other tables in them.

use std::collections::BTreeMap;

use crate::{
    plan::{Answer, Binding, HeldType, Loop, Offer, Plan, names_in},
    systems::{Systems, restriction},
};

/// Of the files that are printed from it.
pub const INDENTATION: &str = "    ";
const NOTHING_INSIDE: &str = "scripts can use nothing in it";

/// The bindings of each function, and on which systems it has them.
pub type FunctionsByName<'a> = BTreeMap<&'a str, Vec<(Systems, Vec<Binding>)>>;

/// What scripts find under a name: a function or a table. It can be one on some systems and the other elsewhere.
#[derive(Default)]
pub struct Entry<'a> {
    /// Of a function or a table, with the systems where that is there.
    documentation: Vec<(Systems, &'a str)>,
    /// Systems can have different bindings.
    pub functions: Vec<(Systems, &'a [Binding])>,
    /// What a loop over a value gives, if this is the table of a type.
    pub loops: Vec<(Systems, &'a Binding)>,
    pub members: BTreeMap<&'a str, Entry<'a>>,
    /// The type that this table belongs to, if scripts can hold values of it, with the systems where
    /// a function has them. Elsewhere it can be a module.
    pub held_type: Option<(&'a HeldType, Systems)>,
    /// Where it is a table with a function somewhere inside, or of a type that scripts can loop over.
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
        self.root_and_held_types().0
    }

    /// The table of the crate, in which that of each held type knows its type, and all of [`Plan::held_types`].
    pub(crate) fn root_and_held_types(&self) -> (Entry<'_>, BTreeMap<&HeldType, Systems>) {
        let held_types = self.held_types();
        let mut root = Entry::default();
        for item in &self.items {
            // Of a type without a name, a script cannot even ask for what is inside.
            let Some(names) = names_inside(&self.crate_name, &item.path) else {
                continue;
            };
            let entry = names.fold(&mut root, |entry, name| {
                entry.members.entry(name).or_default()
            });
            entry.exists_on.extend(item.systems.iter().cloned());
            match &item.answer {
                Answer::Offered(offer) => {
                    let documentation = (item.systems.clone(), &*item.documentation);
                    entry.documentation.push(documentation);
                    match offer {
                        Offer::Function(bindings) => {
                            entry.functions.push((item.systems.clone(), bindings));
                        }
                        Offer::Table(Some(Loop::Offered(entries))) => {
                            entry.loops.push((item.systems.clone(), entries));
                        }
                        Offer::Table(_) => {}
                    }
                }
                Answer::NotAvailable(reason) => entry.not_available.push((&item.systems, reason)),
            }
        }
        root.find_where_offered();
        // Without anything for scripts, the table of the crate is empty, but there.
        root.table_on = self.systems.clone();
        root.offered_on = self.systems.clone();
        for (of, systems) in &held_types {
            let public_on = of.public_on(systems);
            if !public_on.is_empty()
                && let Some(mut names) = names_inside(&self.crate_name, &of.path)
                && let Some(entry) =
                    names.try_fold(&mut root, |entry, name| entry.members.get_mut(name))
            {
                entry.held_type = Some((of, public_on));
            }
        }
        (root, held_types)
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
        let of_loops = self.loops.iter().flat_map(|(systems, _)| systems);
        self.table_on.extend(of_loops.cloned());
        let of_functions = self.functions.iter().flat_map(|(systems, _)| systems);
        self.offered_on = of_functions.chain(&self.table_on).cloned().collect();
    }

    /// If a function and a table share the name on different systems, that of the last one.
    pub fn documentation(&self) -> &'a str {
        self.documentation.last().map_or("", |(_, text)| text)
    }

    /// What scripts find there on these systems. It does not know why something is not available.
    pub fn only_on(&self, on: &Systems) -> Self {
        let only = |systems: &Systems| systems.intersection(on).cloned().collect::<Systems>();
        let members = self.members.iter();
        let members = members.filter(|(_, one)| !one.offered_on.is_disjoint(on));
        let held_type = self.held_type.as_ref();
        Self {
            documentation: those_on(on, &self.documentation),
            functions: those_on(on, &self.functions),
            loops: those_on(on, &self.loops),
            members: members
                .map(|(name, one)| (*name, one.only_on(on)))
                .collect(),
            held_type: held_type.map(|(of, systems)| (*of, only(systems))),
            table_on: only(&self.table_on),
            offered_on: only(&self.offered_on),
            exists_on: only(&self.exists_on),
            not_available: Vec::new(),
        }
    }

    /// The same table with other bindings for its functions. A function without one is not in it, but a table stays.
    pub fn with_functions(&self, functions: &'a FunctionsByName<'a>) -> Self {
        let mut table = self.only_on(&self.table_on);
        for (name, entry) in &mut table.members {
            let bindings = functions.get(name).into_iter().flatten();
            entry.functions = bindings
                .map(|(systems, bindings)| (systems.clone(), &bindings[..]))
                .collect();
        }
        table
            .members
            .retain(|_, entry| !entry.functions.is_empty() || entry.is_table());
        table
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

    /// Why scripts do not find the name on those of these systems where they do not, with the systems of each reason.
    pub fn refusals(&self, on: &Systems) -> BTreeMap<String, Systems> {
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

/// Those that are left on these systems.
fn those_on<T: Copy>(on: &Systems, all: &[(Systems, T)]) -> Vec<(Systems, T)> {
    let all = all.iter();
    let all = all.map(|(systems, one)| (systems.intersection(on).cloned().collect(), *one));
    all.filter(|(systems, _): &(Systems, T)| !systems.is_empty())
        .collect()
}
