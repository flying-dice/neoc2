//! Reads a file of rustdoc's, and refuses one that the rest cannot work with. Nothing after this checks
//! it again.
//!
//! The checks are there so that a file that is damaged, or does not fit, gives no wrong report in silence.
//! They are no protection: the files and the arguments are the developer's own, like the crate, whose code
//! `cargo build` runs.

use std::{collections::HashSet, error::Error, fs, path::Path};

use rustdoc_types::{Crate, FORMAT_VERSION, Id, Item, ItemEnum};
use serde::{Deserialize, de::DeserializeOwned};
use unicode_ident::{is_xid_continue, is_xid_start};

use crate::crates::{members, name_of};

/// How deep the JSON can be nested. Of the crates that we measured, `typenum` needs the most: 390 levels.
/// With 1,000, a debug build can use up its stack on Windows.
const MOST_LEVELS: usize = 512;

#[derive(Deserialize)]
struct Version {
    format_version: u32,
}

pub fn read(file: &Path) -> Result<Crate, Box<dyn Error>> {
    let text = fs::read_to_string(file)?;
    if levels(&text) > MOST_LEVELS {
        return Err(format!("it is nested more than {MOST_LEVELS} levels deep").into());
    }
    // JSON of another version may not even be a `Crate`, so the version comes first.
    let Version { format_version } = parse(&text)?;
    if format_version != FORMAT_VERSION {
        let error = format!("format version {FORMAT_VERSION} expected, got {format_version}");
        return Err(error.into());
    }
    let description: Crate = parse(&text)?;
    if let Some(name) = description.index.values().find_map(wrong_name) {
        return Err(format!("`{name}` cannot be a name in Rust").into());
    }
    if !describes_all_it_names(&description) {
        return Err("it names an item that it does not describe".into());
    }
    if has_namesake_of_rusts_own(&description) {
        return Err("a crate called `std`, `core` or `alloc` is not Rust's own".into());
    }
    Ok(description)
}

/// How deep the arrays and objects of a JSON text are nested.
fn levels(json: &str) -> usize {
    let mut level = 0_usize;
    let mut deepest = 0;
    let mut letters = json.bytes();
    while let Some(letter) = letters.next() {
        match letter {
            b'{' | b'[' => {
                level += 1;
                deepest = deepest.max(level);
            }
            b'}' | b']' => level = level.saturating_sub(1),
            b'"' => skip_text(&mut letters),
            _ => {}
        }
    }
    deepest
}

/// Skips the rest of a text, with the `"` at its end.
fn skip_text(letters: &mut impl Iterator<Item = u8>) {
    while let Some(letter) = letters.next() {
        match letter {
            b'"' => return,
            b'\\' => _ = letters.next(),
            _ => {}
        }
    }
}

/// Like `serde_json::from_str`, which stops at 128 levels. That is not enough for `typenum`. Without the
/// limit, `serde_stacker` has to take care of the stack.
pub fn parse<T: DeserializeOwned>(text: &str) -> serde_json::Result<T> {
    let mut json = serde_json::Deserializer::from_str(text);
    json.disable_recursion_limit();
    let value = T::deserialize(serde_stacker::Deserializer::new(&mut json))?;
    json.end()?;
    Ok(value)
}

/// The first name that cannot be one in Rust. Every name can get into a source for rustc, but not what rustdoc
/// calls a `*`, such as `$crate`. The fields of a tuple have numbers.
fn wrong_name(item: &Item) -> Option<&String> {
    let other = match &item.inner {
        ItemEnum::Use(reexport) if !reexport.is_glob => Some(&reexport.name),
        ItemEnum::ExternCrate { name, .. } => Some(name),
        ItemEnum::Primitive(primitive) => Some(&primitive.name),
        _ => None,
    };
    let is_field = matches!(item.inner, ItemEnum::StructField(_));
    let is_number = |name: &str| !name.is_empty() && name.bytes().all(|c| c.is_ascii_digit());
    let mut names = item.name.iter().chain(other);
    names.find(|name| !(is_name(name) || is_field && is_number(name)))
}

fn is_name(name: &str) -> bool {
    let mut letters = name.chars();
    let is_first = |letter| letter == '_' || is_xid_start(letter);
    letters.next().is_some_and(is_first) && letters.all(is_xid_continue)
}

/// Whether the crate and the parts of every item are there. [`crate::crates::Crates::item`] relies on it.
fn describes_all_it_names(description: &Crate) -> bool {
    let is_there = |id: &Id| description.index.contains_key(id);
    let root = description.index.get(&description.root);
    let mut items = description.index.values();
    matches!(root.map(|root| &root.inner), Some(ItemEnum::Module(root)) if root.is_crate)
        && items.all(|item| match &item.inner {
            ItemEnum::Module(module) => module.items.iter().all(is_there),
            ItemEnum::Impl(implementation) => implementation.items.iter().all(is_there),
            other => {
                let members = members(other);
                let mut parts = members.own.iter().chain(members.implementations);
                parts.all(is_there)
            }
        })
}

/// Whether the crate, or one that it uses, only has the name of one of Rust's own. The rules know the types of
/// those by their paths.
fn has_namesake_of_rusts_own(description: &Crate) -> bool {
    let is_library = |name: &str| ["std", "core", "alloc"].contains(&name);
    // Only Rust's own say in their root how stable they are.
    let root = &description.index[&description.root];
    let is_own = root.stability.is_some() || !is_library(name_of(description));
    // Rust's own are in one folder, or were built from source. Then rustdoc knows no place for their documentation,
    // and a namesake is not noticed. Only why something is not offered can be wrong then: rustc judges every call.
    let others = description.external_crates.values();
    let others = others.filter(|other| is_library(&other.name));
    let folders: HashSet<_> = others.clone().map(|other| other.path.parent()).collect();
    let places: HashSet<_> = others.map(|other| &other.html_root_url).collect();
    !is_own || folders.len() > 1 && places.len() > 1
}
