//! Prints a plan for people, as text that is also Markdown. The messages of rustc are not escaped, so one
//! with special characters can look different when it is rendered.

use std::{collections::BTreeMap, fmt};

use crate::{
    plan::{Answer, Binding, CodeSource, Item, Loop, Offer, Plan},
    systems::restriction,
};

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "# What scripts get of `{}`\n", self.crate_name)?;
        self.write_totals(f)?;
        writeln!(f, "\n## Every public item\n")?;
        self.items.iter().try_for_each(|item| {
            let suffix = restriction(&item.systems, &self.systems)
                .map_or(String::new(), |on| format!(" (only {on})"));
            writeln!(f, "- {item}{suffix}")
        })
    }
}

impl Plan {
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
        for (binding, reason) in &self.not_native {
            write!(f, "\n  - not `{binding}`: {reason}")?;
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
