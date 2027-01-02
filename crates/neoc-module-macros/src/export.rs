//! What `module-bindgen` has written of an exported crate, and the author's own functions in its types.

use std::{env, fs, iter::Peekable, path::Path, str::Lines};

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::Error;

use crate::{
    luau,
    offer::{Entry, Offered, Table},
};

/// What `neoc_build::setup()` sets for an exported crate.
pub const FOLDER: &str = "NEOC_MODULE_EXPORT";
const CRATE: &str = "NEOC_MODULE_EXPORTED";

/// As in `module_bindgen::places`, which says what each is for. What a library with additions does in the tests of `neoc-build` shows that
/// both agree.
const START: char = '\u{1}';

pub struct Export {
    /// What the source calls the type that is around each value of the crate's types.
    pub wrapper: String,
    /// The crate has a global allocator, and a library has only one.
    pub has_allocator: bool,
    pub types: Vec<HeldType>,
    /// The paths of those that have parameters.
    pub generic: Vec<String>,
    /// The Luau types, with the places.
    text: String,
}

/// A type of the crate, or of one that it uses, whose values scripts hold.
#[derive(Clone, PartialEq)]
pub struct HeldType {
    /// As in `regex::Regex`.
    pub path: String,
    pub in_luau: String,
    pub is_copied: bool,
    /// The names that lead to its table. Of another crate's type there is none.
    pub table: Option<Vec<String>>,
}

/// Whether the project exports a crate.
pub fn is_there() -> bool {
    env::var_os(FOLDER).is_some()
}

/// The source that `module-bindgen` has written. It is there after an error too, or the crate would seem unused.
pub fn source() -> syn::Result<TokenStream> {
    let folder = folder()?;
    let file = |name: &str| {
        let path = Path::new(&folder).join(name);
        path.to_string_lossy().into_owned()
    };
    let (source, parts) = (file("bindings.rs"), file("native.parts"));
    // Only this one is not there for all crates already.
    let declared = env::var(CRATE).is_ok_and(|name| name == "alloc");
    let declared = declared.then(|| {
        quote!(
            extern crate alloc;
        )
    });
    Ok(quote! {
        #declared

        #[doc(hidden)]
        #[allow(warnings, clippy::all, clippy::pedantic)]
        mod __neoc_exported {
            ::std::include!(#source);

            // So that rustc sees when they change.
            const TYPES: &[::std::primitive::u8] = ::std::include_bytes!(#parts);
        }
    })
}

fn folder() -> syn::Result<String> {
    env::var(FOLDER).map_err(|_| {
        let message = "there is no crate to export: write `export = \"NAME\"` under `[package.metadata.neoc]` in `Cargo.toml`, and a \
                       `build.rs` that calls `neoc_build::setup()`";
        Error::new(Span::call_site(), message)
    })
}

impl Export {
    /// `None` if the project exports no crate.
    pub fn read() -> syn::Result<Option<Self>> {
        if !is_there() {
            return Ok(None);
        }
        let file = Path::new(&folder()?).join("native.parts");
        let text = fs::read_to_string(&file).map_err(|error| {
            let message = format!("cannot read {}: {error}", file.display());
            Error::new(Span::call_site(), message)
        })?;
        Ok(Some(Self::parse(&text)))
    }

    fn parse(text: &str) -> Self {
        let mut export = Self {
            wrapper: String::new(),
            has_allocator: false,
            types: Vec::new(),
            generic: Vec::new(),
            text: String::new(),
        };
        for line in text.lines() {
            let words: Vec<_> = place(line).unwrap_or_default().split(' ').collect();
            match words[..] {
                ["wrapper", name] => export.wrapper = name.to_owned(),
                ["allocator"] => export.has_allocator = true,
                ["generic", path] => export.generic.push(path.to_owned()),
                ["type", path, in_luau, is_copied, ref table @ ..] => {
                    let table: Vec<_> = table.iter().map(|name| (*name).to_owned()).collect();
                    export.types.push(HeldType {
                        path: path.to_owned(),
                        in_luau: in_luau.to_owned(),
                        is_copied: is_copied == "true",
                        table: (!table.is_empty()).then_some(table),
                    });
                }
                _ => {
                    export.text += line;
                    export.text.push('\n');
                }
            }
        }
        export
    }

    /// The Luau types of the crate and of what the author adds, which takes the place of what has the same name in the crate.
    pub fn types_with(&self, offered: &Offered) -> String {
        let tables = self.text.lines().filter_map(place);
        let tables = tables.filter_map(|place| place.strip_prefix("table"));
        let tables = tables.map(|names| names.split_whitespace().collect());
        let mut writer = Writer {
            offered,
            tables: tables.collect(),
            lines: self.text.lines().peekable(),
            text: String::new(),
        };
        writer.write();
        writer.text
    }
}

impl HeldType {
    /// The type for Rust source, wherever that is.
    pub fn in_rust(&self, span: Span) -> TokenStream {
        let names = self
            .path
            .split("::")
            .map(|name| match name.strip_prefix("r#") {
                Some(raw) => proc_macro2::Ident::new_raw(raw, span),
                None => format_ident!("{name}", span = span),
            });
        quote!(#(::#names)*)
    }
}

/// What a line says, if it is no line of the types.
fn place(line: &str) -> Option<&str> {
    line.strip_prefix(START)
}

struct Writer<'a> {
    offered: &'a Offered,
    /// The names that lead to each table of the crate.
    tables: Vec<Vec<&'a str>>,
    lines: Peekable<Lines<'a>>,
    text: String,
}

impl<'a> Writer<'a> {
    fn write(&mut self) {
        while let Some(line) = self.lines.next() {
            if let Some(place) = place(line) {
                self.write_at(place);
                continue;
            }
            // The documentation of the crate is above it.
            let own = &self.offered.root.documentation;
            if line.starts_with("return ") && !own.is_empty() {
                let has_more = self
                    .text
                    .lines()
                    .last()
                    .is_some_and(|last| last.starts_with("---"));
                let own = if has_more {
                    format!("\n{own}")
                } else {
                    own.clone()
                };
                luau::write_documentation(&mut self.text, "", &own);
            }
            self.write_line(line);
        }
    }

    fn write_line(&mut self, line: &str) {
        self.text += line;
        self.text.push('\n');
    }

    fn write_at(&mut self, place: &str) {
        let (kind, names) = place.split_once(' ').unwrap_or((place, ""));
        let methods = || {
            self.offered
                .methods_of(names)
                .map(Entry::Function)
                .collect()
        };
        match kind {
            "table" => {
                let names: Vec<_> = names.split_whitespace().collect();
                let added = self.added_to(&names);
                let replaced: Vec<_> = added.iter().map(|entry| entry.name()).collect();
                self.write_entries(&added, &replaced);
            }
            "methods" => {
                let methods: Vec<_> = methods();
                // One without a `self` takes the place of a method too, as in the library.
                let of_type = self
                    .offered
                    .types
                    .iter()
                    .filter(|one| one.of.in_luau == names);
                let replaced = of_type.flat_map(|one| &one.functions);
                let replaced: Vec<_> = replaced.map(|function| &*function.name).collect();
                self.write_entries(&methods.iter().collect::<Vec<_>>(), &replaced);
            }
            "no-methods" => {
                let methods: Vec<_> = methods();
                if !methods.is_empty() {
                    self.write_line("    __index: {");
                    for method in &methods {
                        luau::write_entry(&mut self.text, "        ", method);
                    }
                    self.write_line("    },");
                }
            }
            _ => {}
        }
    }

    /// Those that the author adds to the crate's table with these names. What is for a table that the crate has too goes there.
    fn added_to(&self, names: &[&str]) -> Vec<&'a Entry> {
        let root = Some(&self.offered.root);
        let table = names.iter().try_fold(root, |table, name| {
            let inside = table?.entries.iter().find_map(|entry| match entry {
                Entry::Table(inside) if inside.name == *name => Some(inside),
                _ => None,
            });
            Some(inside)
        });
        let entries = table
            .flatten()
            .map_or(&[][..], |table: &Table| &table.entries);
        let is_here = |entry: &&Entry| {
            let names: Vec<_> = names.iter().copied().chain([entry.name()]).collect();
            matches!(entry, Entry::Function(_)) || !self.tables.contains(&names)
        };
        entries.iter().filter(is_here).collect()
    }

    /// What is in a table up to its end without what is replaced, and then what the author adds.
    fn write_entries(&mut self, added: &[&Entry], replaced: &[&str]) {
        while let Some(line) = self.lines.next() {
            let Some(place) = place(line) else {
                self.write_line(line);
                continue;
            };
            if place == "end" {
                break;
            }
            match place.strip_prefix("entry ") {
                Some(name) if replaced.contains(&name) => self.skip_entry(),
                Some(_) => {}
                None => self.write_at(place),
            }
        }
        // The line with the `}` is next.
        let closing = self.lines.peek().copied().unwrap_or_default();
        let indentation = closing.len() - closing.trim_start().len();
        let indentation = " ".repeat(indentation + luau::INDENTATION.len());
        for entry in added {
            luau::write_entry(&mut self.text, &indentation, entry);
        }
    }

    /// Up to the next entry or the end of the table that it is in.
    fn skip_entry(&mut self) {
        let mut depth = 0;
        while let Some(line) = self.lines.peek() {
            match place(line) {
                Some(place) if place.starts_with("table") => depth += 1,
                Some("end") if depth > 0 => depth -= 1,
                Some(_) if depth == 0 => return,
                _ => {}
            }
            self.lines.next();
        }
    }
}

#[cfg(test)]
impl Export {
    pub fn of(types: Vec<HeldType>) -> Self {
        Self {
            types,
            ..Self::parse("")
        }
    }
}
