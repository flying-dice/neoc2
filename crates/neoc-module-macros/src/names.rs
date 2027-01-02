//! Which type of the exported crate a name in the author's module is. A macro cannot ask rustc, but the `use` items of the module say it. The functions
//! for `neoc` have the whole path then, so rustc refuses them if this is wrong.

use syn::{Error, Path, Type, UseTree, ext::IdentExt};

use crate::export::{Export, HeldType};

/// A `use` can name another one, as in `use regex::bytes; use bytes::Regex;`.
const MOST_STEPS: usize = 16;

#[derive(Default)]
pub struct Names {
    export: Option<Export>,
    uses: Vec<Use>,
}

struct Use {
    /// The module of the author that it is in.
    module: Path,
    /// `None` for all that is at the path.
    name: Option<String>,
    path: Vec<String>,
}

/// Where a signature is.
#[derive(Clone, Copy)]
pub struct Scope<'a> {
    pub names: &'a Names,
    pub module: &'a Path,
    /// What `Self` is.
    pub itself: Option<&'a HeldType>,
}

impl Names {
    pub fn new(export: Option<Export>) -> Self {
        Self {
            export,
            uses: Vec::new(),
        }
    }

    pub fn into_export(self) -> Option<Export> {
        self.export
    }

    pub fn add(&mut self, module: &Path, tree: &UseTree) {
        for (name, path) in names_in(tree) {
            self.uses.push(Use {
                module: module.clone(),
                name,
                path,
            });
        }
    }
}

impl<'a> Scope<'a> {
    /// The type of the exported crate that is meant, if it is one.
    pub fn held(&self, of: &Type) -> Option<&'a HeldType> {
        let Type::Path(of) = of else { return None };
        if of.qself.is_some() || of.path.segments.iter().any(|one| !one.arguments.is_none()) {
            return None;
        }
        if of.path.is_ident("Self") {
            return self.itself;
        }
        let export = self.names.export.as_ref()?;
        let paths = self.paths(&of.path);
        export
            .types
            .iter()
            .find(|held| paths.contains(&unraw(&held.path)))
    }

    /// What the path can be, from the crates on.
    fn paths(&self, path: &Path) -> Vec<String> {
        let names = path
            .segments
            .iter()
            .map(|one| one.ident.unraw().to_string());
        let mut names: Vec<_> = names.collect();
        let here = || {
            self.names
                .uses
                .iter()
                .filter(|one| one.module == *self.module)
        };
        for _ in 0..MOST_STEPS {
            if path.leading_colon.is_some() {
                break;
            }
            if names[0] == "self" && names.len() > 1 {
                names.remove(0);
            }
            let named = here().find(|one| one.name.as_ref() == Some(&names[0]));
            let Some(named) = named else { break };
            // As in `use regex;`.
            if named.path == names[..1] {
                break;
            }
            names.splice(..1, named.path.iter().cloned());
        }
        let all = here().filter(|one| one.name.is_none());
        let in_all = all.map(|one| [&one.path[..], &names].concat().join("::"));
        let in_all: Vec<_> = in_all.collect();
        [names.join("::")].into_iter().chain(in_all).collect()
    }

    /// Why scripts cannot hold the type, if it can be one of the exported crate.
    pub fn refusal(&self, of: &Type) -> Option<String> {
        let export = self.names.export.as_ref()?;
        let Type::Path(path) = of else { return None };
        let last = path.path.segments.last()?.ident.unraw().to_string();
        let is_called_so = |path: &&str| unraw(path).rsplit("::").next() == Some(&last);
        if export
            .generic
            .iter()
            .map(String::as_str)
            .any(|path| is_called_so(&path))
        {
            return Some(
                "this type has parameters, and only the crate's own functions can take or give it"
                    .to_owned(),
            );
        }
        let paths = export.types.iter().map(|held| &*held.path);
        let paths: Vec<_> = paths.filter(is_called_so).collect();
        if paths.is_empty() {
            return None;
        }
        Some(format!(
            "write the path of the type from its crate: `{}`",
            paths.join("` or `")
        ))
    }

    /// The type that an `impl` adds to.
    pub fn held_by_impl(&self, of: &Type) -> syn::Result<&'a HeldType> {
        self.held(of).ok_or_else(|| {
            let message = self.refusal(of).unwrap_or_else(|| {
                "no function of the exported crate takes or gives this type, so scripts never hold one. For a type of one's own, \
                 write the `impl` outside of this module"
                    .to_owned()
            });
            Error::new_spanned(of, message)
        })
    }
}

/// Whether the path itself says that it leads to something of the library.
pub fn is_own(path: &Path) -> bool {
    is_word_for_own(&path.segments[0].ident.to_string())
}

/// Whether this `use` in the module makes the path lead to something of the library.
pub fn leads_to_own(path: &Path, tree: &UseTree) -> bool {
    let first = path.segments[0].ident.unraw().to_string();
    let mut named = names_in(tree).into_iter();
    named.any(|(name, path)| name.as_ref() == Some(&first) && is_word_for_own(&path[0]))
}

fn is_word_for_own(name: &str) -> bool {
    matches!(name, "crate" | "self" | "super")
}

/// Each name that the `use` brings, with its path. `None` stands for all at the path.
fn names_in(tree: &UseTree) -> Vec<(Option<String>, Vec<String>)> {
    let under = |name: String, all: Vec<(Option<String>, Vec<String>)>| {
        let all = all.into_iter().map(|(inside, path)| {
            let path = [vec![name.clone()], path].concat();
            // `regex::{self}` is `regex`.
            if path.last().is_some_and(|last| last == "self") && path.len() > 1 {
                let path = path[..path.len() - 1].to_vec();
                let inside = inside.filter(|inside| inside != "self");
                return (inside.or_else(|| path.last().cloned()), path);
            }
            (inside, path)
        });
        all.collect()
    };
    match tree {
        UseTree::Path(path) => under(path.ident.unraw().to_string(), names_in(&path.tree)),
        UseTree::Name(name) => {
            let name = name.ident.unraw().to_string();
            vec![(Some(name.clone()), vec![name])]
        }
        UseTree::Rename(rename) => {
            let new = rename.rename.unraw().to_string();
            vec![(Some(new), vec![rename.ident.unraw().to_string()])]
        }
        UseTree::Glob(_) => vec![(None, Vec::new())],
        UseTree::Group(group) => group.items.iter().flat_map(names_in).collect(),
    }
}

fn unraw(path: &str) -> String {
    path.replace("r#", "")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(module: &[&str], of: &str) -> Option<String> {
        let held = |path: &str| HeldType {
            path: path.to_owned(),
            in_luau: "Regex".to_owned(),
            is_copied: false,
            table: None,
        };
        let export = Export::of(vec![held("regex::Regex"), held("regex::bytes::Regex")]);
        let mut names = Names::new(Some(export));
        let own: Path = syn::parse_quote!(own);
        for one in module {
            let one: syn::ItemUse = syn::parse_str(one).unwrap();
            names.add(&own, &one.tree);
        }
        names.add(
            &syn::parse_quote!(own::other),
            &syn::parse_quote!(nothing::Regex),
        );
        let scope = Scope {
            names: &names,
            module: &own,
            itself: None,
        };
        let found = scope.held(&syn::parse_str(of).unwrap());
        found.map(|held| held.path.clone())
    }

    #[test]
    fn a_name_is_what_the_module_says() {
        let bytes = Some("regex::bytes::Regex");
        let text = Some("regex::Regex");
        for (module, of, expected) in [
            (&[][..], "regex::Regex", text),
            (&[], "::regex::bytes::Regex", bytes),
            (&[], "Regex", None),
            (&["use regex::Regex;"], "Regex", text),
            (&["use regex::bytes::Regex;"], "Regex", bytes),
            (&["use regex::bytes::Regex;"], "self::Regex", bytes),
            (
                &["use regex::{self, bytes::{self, Regex as Other}};"],
                "Other",
                bytes,
            ),
            (
                &["use regex::{self, bytes::{self, Regex as Other}};"],
                "bytes::Regex",
                bytes,
            ),
            (
                &["use regex::{self, bytes::{self, Regex as Other}};"],
                "regex::Regex",
                text,
            ),
            (&["use regex;"], "regex::Regex", text),
            (
                &["use regex as re;", "use re::bytes as b;"],
                "b::Regex",
                bytes,
            ),
            (&["use regex::bytes::*;"], "Regex", bytes),
            (&["use crate::Regex;"], "Regex", None),
            (&["use regex::bytes::Regex;"], "Regex<'static>", None),
            (&["use a as b;", "use b as a;"], "a::Regex", None),
        ] {
            assert_eq!(held(module, of).as_deref(), expected, "{module:?} {of}");
        }
    }
}
