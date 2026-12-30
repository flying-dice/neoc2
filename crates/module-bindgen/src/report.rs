//! Prints a plan for people, as text that is also Markdown. The messages of rustc are not escaped, so one
//! with special characters can look different when it is rendered.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Write},
};

use crate::{
    plan::{Answer, Binding, CodeSource, Item, Loop, Needs, Offer, Plan, names_in},
    systems::{Systems, restriction},
};

/// What the summary of the gaps says for each. `Other` is the last one of the enum, so its place gives the length.
const NEEDS: [(Needs, &str); Needs::Other as usize + 1] = [
    (Needs::Objects, "for what it cannot do with objects"),
    (Needs::SeveralResults, "for several results"),
    (Needs::Async, "for `async`"),
    (Needs::AnyValue, "for a value of any type"),
    (Needs::Other, "for something else"),
    (Needs::LeftOut, "left out by the package"),
];

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "# What scripts get of `{}`\n", self.crate_name)?;
        self.write_totals(f)?;
        if !self.own_allocator.is_empty() {
            let on = restriction(&self.own_allocator, &self.systems);
            let on = on.map_or(String::new(), |on| format!(" (only {on})"));
            writeln!(
                f,
                "\nThe library has the global allocator of a crate that it uses, so `neoc` collects its objects in time only if that one is wrapped in `neoc_module::Counting`{on}."
            )?;
        }
        writeln!(f, "\n## Every public item\n")?;
        self.items.iter().try_for_each(|item| {
            let suffix = restriction(&item.systems, &self.systems)
                .map_or(String::new(), |on| format!(" (only {on})"));
            writeln!(f, "- {item}{suffix}")?;
            // Without any signature, the reason of the item says why.
            let missing = item
                .missing
                .iter()
                .filter(|_| matches!(item.answer, Answer::Offered(_)));
            for one in missing {
                writeln!(f, "  - not `{}`: {}", one.signature, one.reason)?;
            }
            Ok(())
        })
    }
}

impl Plan {
    /// The part of the report of a native module that lists each signature that the bindings have and the module has not,
    /// after how many there are. A signature that the module has on some systems only
    /// counts as in it and as not in it.
    pub(crate) fn gaps(&self) -> String {
        let mut of_bindings = BTreeSet::new();
        let mut of_module = BTreeSet::new();
        let mut missing: BTreeMap<_, Systems> = BTreeMap::new();
        // What is not in the crate, such as a type without a name, is not in the bindings either.
        let items = self
            .items
            .iter()
            .filter(|item| names_in(&item.path).next() == Some(&self.crate_name));
        for item in items {
            let path = item.path_in_report();
            if let Answer::Offered(Offer::Function(bindings)) = &item.answer {
                for binding in bindings {
                    let signature = (path.clone(), binding.to_string());
                    of_bindings.insert(signature.clone());
                    of_module.insert(signature);
                }
            }
            for one in &item.missing {
                of_bindings.insert((path.clone(), one.signature.clone()));
                let systems = missing.entry((path.clone(), one)).or_default();
                systems.extend(item.systems.iter().cloned());
            }
        }

        let mut text = format!(
            "## Signatures that a native module of `{}` does not have\n\n\
             | signatures | count |\n|---|---|\n\
             | of the bindings | {} |\n\
             | of the native module | {} |\n",
            self.crate_name,
            of_bindings.len(),
            of_module.len()
        );
        // Writing into a `String` does not fail.
        for (needs, words) in NEEDS {
            let of_these = missing.keys().filter(|(_, one)| one.needs == needs);
            let of_these: BTreeSet<_> =
                of_these.map(|(path, one)| (path, &one.signature)).collect();
            // Or else the report of each package that leaves nothing out would have the row.
            if needs != Needs::LeftOut || !of_these.is_empty() {
                let _ = writeln!(text, "| not in it, {words} | {} |", of_these.len());
            }
        }
        if !missing.is_empty() {
            text.push('\n');
        }
        for ((path, one), systems) in &missing {
            let on = restriction(systems, &self.systems);
            let on = on.map_or(String::new(), |on| format!(" (only {on})"));
            let _ = writeln!(text, "- `{path}` `{}`: {}{on}", one.signature, one.reason);
        }
        text
    }

    fn write_totals(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut totals: BTreeMap<&str, [usize; 2]> = BTreeMap::new();
        for item in &self.items {
            for row in [item.kind, "all"] {
                let [offered, not_available] = totals.entry(row).or_default();
                let count = match item.answer {
                    Answer::Offered(_) => offered,
                    Answer::NotAvailable(_) => not_available,
                };
                *count += 1;
            }
        }
        writeln!(
            f,
            "| listed below | offered | not available |\n|---|---|---|"
        )?;
        for (kind, [offered, not_available]) in totals {
            writeln!(f, "| {kind} | {offered} | {not_available} |")?;
        }
        Ok(())
    }
}

impl fmt::Display for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path_in_report();
        write!(f, "{} `{path}`", self.kind)?;
        match &self.answer {
            Answer::Offered(Offer::Table(entries)) => {
                write!(f, ": a table")?;
                match entries {
                    None => {}
                    Some(Loop::Offered(entries)) => {
                        write!(
                            f,
                            ", and a loop over a value gives `{}`",
                            entries.result.rust
                        )?;
                    }
                    Some(Loop::NotAvailable(reason)) => {
                        write!(f, ", without loops over a value: {reason}")?;
                    }
                }
            }
            Answer::Offered(Offer::Function(bindings)) => {
                let calls = bindings.iter().map(|binding| format!("`{binding}`"));
                write!(f, ": offered as {}", calls.collect::<Vec<_>>().join(" or "))?;
            }
            Answer::NotAvailable(reason) => return write!(f, ": not available: {reason}"),
        }
        if !self.is_luau_name() {
            write!(f, ", which a script writes as `[\"{}\"]`", self.name())?;
        }
        Ok(())
    }
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parameters = self.parameters.iter().map(|parameter| &*parameter.of.rust);
        let parameters = parameters.collect::<Vec<_>>().join(", ");
        write!(f, "({parameters}) -> {}", self.result.rust)?;
        match &self.error {
            None => Ok(()),
            Some(CodeSource::Fixed(code)) => write!(f, ", or the error '{code}'"),
            Some(CodeSource::Kind { otherwise }) => {
                write!(f, ", or an error by its kind, else '{otherwise}'")
            }
        }
    }
}
