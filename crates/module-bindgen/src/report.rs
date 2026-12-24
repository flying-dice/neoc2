//! Prints a plan for people: first how much is offered and why the rest is not, then every item.

use std::{cmp::Reverse, collections::BTreeMap, fmt};

use crate::plan::{Answer, Item, ItemKind, Location, Missing, Offer, Plan};

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "# What scripts get of `{}`\n", self.crate_name)?;
        self.write_totals(f)?;
        self.write_never(f)?;
        self.write_missing(f)?;
        writeln!(f, "\n## Every public item\n")?;
        self.items
            .iter()
            .try_for_each(|item| writeln!(f, "- {item}"))
    }
}

impl Plan {
    fn write_totals(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut totals: BTreeMap<&str, Totals> = BTreeMap::new();
        for item in &self.items {
            for row in [kind_name(item.kind), "all"] {
                let row = totals.entry(row).or_default();
                match item.answer {
                    Answer::Offered(_) => row.offered += 1,
                    Answer::NotYet(_) => row.not_yet += 1,
                    Answer::Never(_) => row.never += 1,
                }
            }
        }
        writeln!(
            f,
            "| listed below | offered | not available yet | not available |\n|---|---|---|---|"
        )?;
        for (kind, row) in totals {
            writeln!(
                f,
                "| {kind} | {} | {} | {} |",
                row.offered, row.not_yet, row.never
            )?;
        }
        writeln!(
            f,
            "\nAn item has one line for each different answer that its paths have. Paths that do not work \
             are only listed if none does. Different items with the same path have a line each, even if \
             the lines are the same.\n\
             Implementations of traits are not listed. What they give to a type is not available yet.\n\
             Not listed, because rustdoc does not tell about it: what is `#[doc(hidden)]`, methods in \
             `impl dyn Trait`, and what a crate adds to slices, arrays, references and raw pointers of \
             another one."
        )
    }

    fn write_never(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut items: BTreeMap<&str, usize> = BTreeMap::new();
        for item in &self.items {
            if let Answer::Never(reason) = &item.answer {
                *items.entry(reason.group()).or_default() += 1;
            }
        }
        writeln!(f, "\n| not available, because | listed |\n|---|---|")?;
        for (reason, items) in most_first(items, |&items| items) {
            writeln!(f, "| {reason} | {items} |")?;
        }
        Ok(())
    }

    fn write_missing(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut waiting: BTreeMap<Missing, WaitingItems> = BTreeMap::new();
        for item in &self.items {
            if let Answer::NotYet(missing) = &item.answer {
                for &reason in missing {
                    let row = waiting.entry(reason).or_default();
                    row.all += 1;
                    row.for_this_only += usize::from(missing.len() == 1);
                }
            }
        }
        writeln!(
            f,
            "\n| not available yet, because | listed | for no other reason |\n|---|---|---|"
        )?;
        for (reason, row) in most_first(waiting, |row| row.all) {
            writeln!(f, "| {reason} | {} | {} |", row.all, row.for_this_only)?;
        }
        Ok(())
    }
}

/// How many items have each answer.
#[derive(Default)]
struct Totals {
    offered: usize,
    not_yet: usize,
    never: usize,
}

/// How many items are not available yet for one reason.
#[derive(Default)]
struct WaitingItems {
    all: usize,
    for_this_only: usize,
}

fn most_first<K, V>(rows: BTreeMap<K, V>, items: impl Fn(&V) -> usize) -> Vec<(K, V)> {
    let mut rows: Vec<_> = rows.into_iter().collect();
    rows.sort_by_key(|(_, count)| Reverse(items(count)));
    rows
}

impl fmt::Display for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", kind_name(self.kind), self.location)?;
        match &self.answer {
            Answer::Offered(Offer::Table) => write!(f, ": offered"),
            Answer::Offered(Offer::Function(bindings)) => {
                let calls = bindings.iter().map(|binding| format!("`{binding}`"));
                let calls: Vec<String> = calls.collect();
                write!(f, ": offered as {}", calls.join(" or "))
            }
            Answer::Never(reason) => write!(f, ": not available: {reason}"),
            Answer::NotYet(missing) => {
                let reasons: Vec<String> = missing.iter().map(Missing::to_string).collect();
                write!(f, ": not available yet: {}", reasons.join(", and "))
            }
        }?;
        let is_offered = matches!(self.answer, Answer::Offered(_));
        let write_luau_name_if_other = |f: &mut fmt::Formatter<'_>, location: &Location| {
            if is_offered && !location.is_luau_name() {
                write!(f, ", which a script writes as `[\"{}\"]`", location.name())?;
            }
            Ok(())
        };
        write_luau_name_if_other(f, &self.location)?;
        self.also.iter().try_for_each(|other| {
            write!(f, "; also {other}")?;
            write_luau_name_if_other(f, other)
        })
    }
}

fn kind_name(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Module => "module",
        ItemKind::ExternCrate => "crate",
        ItemKind::Use => "re-export",
        ItemKind::Struct => "struct",
        ItemKind::StructField => "field",
        ItemKind::Union => "union",
        ItemKind::Enum => "enum",
        ItemKind::Variant => "variant",
        ItemKind::Function => "function",
        ItemKind::TypeAlias => "type alias",
        ItemKind::Constant => "constant",
        ItemKind::Trait => "trait",
        ItemKind::TraitAlias => "trait alias",
        ItemKind::Impl => "implementation",
        ItemKind::Static => "static",
        ItemKind::ExternType => "extern type",
        ItemKind::Macro | ItemKind::ProcAttribute | ItemKind::ProcDerive => "macro",
        ItemKind::AssocConst => "associated constant",
        ItemKind::AssocType => "associated type",
        ItemKind::Primitive => "primitive type",
        ItemKind::Keyword => "keyword",
        ItemKind::Attribute => "attribute",
    }
}
