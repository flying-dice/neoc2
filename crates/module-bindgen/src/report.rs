//! Prints a plan for people: first how much is offered and why the rest is not, then every item.

use std::{collections::BTreeMap, fmt};

use rustdoc_types::ItemKind;

use crate::plan::{Answer, Item, Location, Missing, Offer, Plan, Takes};

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "# What scripts get of `{}`\n", self.crate_name)?;
        self.write_totals(f)?;
        self.write_reasons(f)?;
        writeln!(f, "\n## Every public item\n")?;
        self.items
            .iter()
            .try_for_each(|item| writeln!(f, "- {item}"))
    }
}

#[derive(Default)]
struct Total {
    offered: usize,
    not_yet: usize,
    never: usize,
}

impl Plan {
    fn write_totals(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut totals: BTreeMap<&str, Total> = BTreeMap::new();
        for item in &self.items {
            for row in [kind_name(item.kind), "all"] {
                let total = totals.entry(row).or_default();
                match item.answer {
                    Answer::Offered(_) => total.offered += 1,
                    Answer::NotYet(_) => total.not_yet += 1,
                    Answer::Never(_) => total.never += 1,
                }
            }
        }
        writeln!(
            f,
            "| public items | offered | not yet | never |\n|---|---|---|---|"
        )?;
        for (kind, total) in totals {
            let Total {
                offered,
                not_yet,
                never,
            } = total;
            writeln!(f, "| {kind} | {offered} | {not_yet} | {never} |")?;
        }
        writeln!(
            f,
            "\nFor {} of the offered functions, rustc still has to say which types fit.",
            self.items.iter().filter(|item| has_open_type(item)).count()
        )?;
        writeln!(
            f,
            "{} implementations of traits are not listed. What they give to a type is not \
             available yet.",
            self.implementations
        )?;
        writeln!(
            f,
            "Not listed, because rustdoc does not tell about it: what is `#[doc(hidden)]`, methods \
             in `impl dyn Trait`, and what a crate adds to slices, arrays, references and raw \
             pointers of another one."
        )
    }

    fn write_reasons(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut never: BTreeMap<&str, usize> = BTreeMap::new();
        let mut not_yet: BTreeMap<Missing, (usize, usize)> = BTreeMap::new();
        for item in &self.items {
            match &item.answer {
                Answer::Offered(_) => {}
                Answer::Never(reason) => *never.entry(reason.group()).or_default() += 1,
                Answer::NotYet(missing) => {
                    for &reason in missing {
                        let (all, alone) = not_yet.entry(reason).or_default();
                        *all += 1;
                        *alone += usize::from(missing.len() == 1);
                    }
                }
            }
        }

        writeln!(f, "\n| never, because | items |\n|---|---|")?;
        let mut never: Vec<_> = never.into_iter().collect();
        never.sort_by_key(|&(_, items)| std::cmp::Reverse(items));
        for (reason, items) in never {
            writeln!(f, "| {reason} | {items} |")?;
        }

        writeln!(
            f,
            "\n| not yet, because | items | for no other reason |\n|---|---|---|"
        )?;
        let mut not_yet: Vec<_> = not_yet.into_iter().collect();
        not_yet.sort_by_key(|&(_, (items, _))| std::cmp::Reverse(items));
        for (reason, (items, alone)) in not_yet {
            writeln!(f, "| {reason} | {items} | {alone} |")?;
        }
        Ok(())
    }
}

impl fmt::Display for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", kind_name(self.kind), self.location)?;
        match &self.answer {
            Answer::Offered(Offer::Table) => write!(f, ": offered"),
            Answer::Offered(Offer::Function(binding)) => write!(f, ": offered as `{binding}`"),
            Answer::Never(reason) => write!(f, ": not available: {reason}"),
            Answer::NotYet(missing) => {
                let reasons: Vec<String> = missing.iter().map(Missing::to_string).collect();
                write!(f, ": not available yet: {}", reasons.join(", and "))
            }
        }?;
        let is_offered = matches!(self.answer, Answer::Offered(_));
        let write_name = |f: &mut fmt::Formatter<'_>, location: &Location| {
            if is_offered && !location.is_luau_name() {
                write!(f, ", which a script writes as `[\"{}\"]`", location.name())?;
            }
            Ok(())
        };
        write_name(f, &self.location)?;
        self.also.iter().try_for_each(|other| {
            write!(f, "; also {other}")?;
            write_name(f, other)
        })
    }
}

fn has_open_type(item: &Item) -> bool {
    matches!(&item.answer, Answer::Offered(Offer::Function(binding))
        if binding.parameters.iter().any(|takes| matches!(takes, Takes::Open(_))))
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
