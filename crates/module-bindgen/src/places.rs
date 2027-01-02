//! Places in the Luau types where an author's own functions go. `neoc-module-macros` reads them, and nothing else does.
//!
//! Each is a line of its own behind a character that no other line of the file begins with:
//!
//! - `wrapper NAME`: what the source calls the type that is around each value of another crate's type.
//! - `allocator`: a crate has a global allocator, so the library gets no other.
//! - `type PATH NAME COPIED [TABLE ..]`: a type of values that scripts hold, by its path in Rust and its name in Luau. Then whether Rust copies it,
//!   as `true` or `false`, and the names that lead to its table, if the crate has one for it.
//! - `generic PATH`: another one, which has type parameters.
//! - `table [NAME ..]`, behind the `{` of the table that these names lead to, and `methods NAME`, behind that of the methods of a type.
//! - `no-methods NAME`: where those would be.
//! - `entry NAME`, before each entry of these two.
//! - `end`, before their `}`.

use crate::{
    plan::{HeldType, Plan, names_in},
    source::Host,
    types::names_of_types,
};

pub const TABLE: &str = "table";
pub const METHODS: &str = "methods";
pub const NO_METHODS: &str = "no-methods";
pub const ENTRY: &str = "entry";
pub const END: &str = "end";

/// What each of them begins with.
const START: char = '\u{1}';

pub fn write(text: &mut String, place: &str) {
    text.push(START);
    *text += place;
    text.push('\n');
}

/// Only the types.
pub fn without(text: &str) -> String {
    let lines = text.split_inclusive('\n');
    lines.filter(|line| !line.starts_with(START)).collect()
}

/// That of the functions of a type, if it is one of the crate's own tables.
pub fn table_of(crate_name: &str, of: &HeldType) -> Option<String> {
    let mut names = names_in(&of.path);
    let is_here = names.next() == Some(crate_name);
    is_here.then(|| {
        let names: Vec<_> = names.collect();
        format!("{TABLE} {}", names.join(" "))
    })
}

impl Plan {
    /// The types of a native module with all of these places.
    pub(crate) fn types_for_additions(&self) -> String {
        let host = Host::native(&self.crate_name);
        let mut text = String::new();
        let Host::Native { wrapper } = host else {
            unreachable!("it is for a native module")
        };
        write(&mut text, &format!("wrapper {wrapper}"));
        if !self.own_allocator.is_empty() {
            write(&mut text, "allocator");
        }
        for (of, name) in names_of_types(self) {
            let path = &of.path;
            if !of.parameters.is_empty() {
                write(&mut text, &format!("generic {path}"));
            } else if of.hidden_on.is_empty() {
                let is_copied = !of.copied_on.is_empty();
                let table = table_of(&self.crate_name, of).unwrap_or_default();
                let table = table.strip_prefix(TABLE).unwrap_or_default();
                write(&mut text, &format!("type {path} {name} {is_copied}{table}"));
            }
        }
        text + &self.types_with_places(host)
    }
}

#[cfg(test)]
mod tests {
    use super::{TABLE, without, write};

    #[test]
    fn places_are_not_part_of_the_types() {
        let mut text = "return {\n".to_owned();
        write(&mut text, TABLE);
        text += "    --- \u{1} is no place.\n}\n";
        assert_eq!(without(&text), "return {\n    --- \u{1} is no place.\n}\n");
    }
}
