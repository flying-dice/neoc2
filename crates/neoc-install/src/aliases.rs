use std::collections::BTreeMap;

use jsonc_parser::{
    ParseOptions,
    cst::{CstInputValue, CstObject, CstObjectProp, CstRootNode},
};

use crate::{Error, manifest};

/// Where the aliases of packages are, for Luau.
pub const FILE: &str = ".luaurc";
/// Luau takes no folder that has both this and a `.luaurc`.
pub const LUAU_FILE: &str = ".config.luau";

/// Names, without the `@`, and the paths that they stand for.
pub type Aliases = BTreeMap<String, String>;

/// Changes a `.luaurc` so that these are its aliases whose paths start with `path_prefix`, and leaves the rest as it is, comments too.
///
/// `Err` if one of the names is an alias for something else there.
pub fn replace(text: &str, path_prefix: &str, aliases: &Aliases) -> Result<String, Error> {
    let root = parse(text)?;
    let object = root.object_value_or_create().ok_or("it is not an object")?;
    if object.get("aliases").is_none() && aliases.is_empty() {
        return Ok(text.to_owned());
    }
    let table = object
        .object_value_or_create("aliases")
        .ok_or("its `aliases` are not an object")?;
    for property in table.properties() {
        let name = name_of(&property);
        let is_ours = has_prefix(&property, path_prefix);
        let wanted = aliases
            .keys()
            .find(|wanted| wanted.eq_ignore_ascii_case(&name));
        match wanted {
            Some(wanted) if !is_ours => {
                return Err(format!(
                    "it already has an alias `{name}` for something else. Give the package another name than `{wanted}` in {}",
                    manifest::FILE
                ));
            }
            Some(wanted) if name == *wanted => {
                property.set_value(CstInputValue::String(aliases[wanted].clone()));
            }
            _ if is_ours => property.remove(),
            _ => {}
        }
    }
    for (name, path) in aliases {
        if table.get(name).is_none() {
            table.append(name, CstInputValue::String(path.clone()));
        }
    }
    let mut changed = root.to_string();
    if changed != text && !changed.ends_with('\n') {
        changed.push('\n');
    }
    Ok(changed)
}

/// The names of the aliases in a `.luaurc` whose paths do not start with `path_prefix`. Empty if it cannot be read.
pub fn names_of_others(text: &str, path_prefix: &str) -> Vec<String> {
    let aliases = parse(text)
        .ok()
        .and_then(|root| root.object_value()?.object_value("aliases"));
    let properties = aliases.iter().flat_map(CstObject::properties);
    let others = properties.filter(|property| !has_prefix(property, path_prefix));
    others.map(|property| name_of(&property)).collect()
}

fn parse(text: &str) -> Result<CstRootNode, Error> {
    CstRootNode::parse(text, &ParseOptions::default()).map_err(|error| error.to_string())
}

fn name_of(property: &CstObjectProp) -> String {
    property.decoded_name().unwrap_or_default()
}

fn has_prefix(property: &CstObjectProp, path_prefix: &str) -> bool {
    let path = property
        .value()
        .and_then(|value| value.as_string_lit()?.decoded_value().ok());
    path.is_some_and(|path| path.starts_with(path_prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aliases(pairs: &[(&str, &str)]) -> Aliases {
        pairs
            .iter()
            .map(|(name, path)| ((*name).to_owned(), (*path).to_owned()))
            .collect()
    }

    #[test]
    fn a_new_file_has_only_the_aliases() {
        let text = replace("", "./p/", &aliases(&[("pears", "./p/pears")])).unwrap();
        assert_eq!(
            text,
            "{\n  \"aliases\": {\n    \"pears\": \"./p/pears\"\n  }\n}\n"
        );
    }

    #[test]
    fn everything_else_stays() {
        let before = r#"{
    // Mine
    "languageMode": "strict",
    "aliases": {
        "shop": "./shop", // also mine
        "old": "./p/old",
        "pears": "./p/pears1"
    }
}
"#;
        let after = replace(
            before,
            "./p/",
            &aliases(&[("pears", "./p/pears2"), ("figs", "./p/figs")]),
        )
        .unwrap();
        let expected = r#"{
    // Mine
    "languageMode": "strict",
    "aliases": {
        "shop": "./shop", // also mine
        "pears": "./p/pears2",
        "figs": "./p/figs"
    }
}
"#;
        assert_eq!(after, expected);
        assert_eq!(names_of_others(&after, "./p/"), ["shop"]);
    }

    #[test]
    fn nothing_changes_without_a_reason() {
        for text in ["", "{}", "{ \"aliases\": { \"a\": \"./a\" } }"] {
            assert_eq!(replace(text, "./p/", &Aliases::new()).unwrap(), text);
        }
    }

    #[test]
    fn an_alias_of_the_project_is_not_replaced() {
        let error = replace(
            r#"{"aliases": {"Pears": "./mine"}}"#,
            "./p/",
            &aliases(&[("pears", "./p/pears")]),
        );
        assert!(error.unwrap_err().contains("already has an alias `Pears`"));
    }

    #[test]
    fn a_broken_file_is_an_error() {
        for text in ["{", "[]", r#"{"aliases": 1}"#] {
            assert!(
                replace(text, "./p/", &aliases(&[("a", "./p/a")])).is_err(),
                "{text}"
            );
        }
    }
}
