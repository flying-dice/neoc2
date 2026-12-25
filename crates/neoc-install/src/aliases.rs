use std::collections::BTreeMap;

use jsonc_parser::{
    ParseOptions,
    cst::{CstInputValue, CstObjectProp, CstRootNode},
};

use crate::{Error, luau_data, manifest};

/// Where Luau looks for aliases.
pub const FILE: &str = ".luaurc";
/// The other file for them. Luau takes no folder that has both.
pub const LUAU_FILE: &str = ".config.luau";

/// Names, without the `@`, and the paths that they stand for.
pub type Aliases = BTreeMap<String, String>;

/// Changes a `.luaurc` so that these are its aliases that lead into `folder`, and leaves the rest as it is, comments too.
///
/// `Err` if one of the names is an alias for something else there.
pub fn replace(text: &str, folder: &str, aliases: &Aliases) -> Result<String, Error> {
    let root = parse(text)?;
    let object = root.object_value_or_create().ok_or("it is not an object")?;
    if object.get("aliases").is_none() && aliases.is_empty() {
        return Ok(text.to_owned());
    }
    let table = object
        .object_value_or_create("aliases")
        .ok_or("its `aliases` are not an object")?;
    let wanted_names: BTreeMap<_, _> = aliases
        .iter()
        .map(|(name, path)| (name.to_ascii_lowercase(), (name, path)))
        .collect();
    for property in table.properties() {
        let name = name_of(&property);
        let is_ours = path_of(&property).is_some_and(|path| leads_into(&path, folder));
        match wanted_names.get(&name.to_ascii_lowercase()) {
            Some((wanted, _)) if !is_ours => {
                return Err(is_taken(&name, wanted));
            }
            Some((wanted, path)) if name == **wanted => {
                property.set_value(CstInputValue::String((*path).clone()));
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

/// As [`replace`], for a `.config.luau`. `Err` also if that is more than plain data.
pub fn replace_in_luau(text: &str, folder: &str, aliases: &Aliases) -> Result<String, Error> {
    let mut text = text.to_owned();
    // One at a time, because each moves what is behind it.
    while let Some(changed) = next_change(&text, folder, aliases)? {
        text = changed;
    }
    Ok(text)
}

/// `None` if nothing is left to do.
fn next_change(text: &str, folder: &str, aliases: &Aliases) -> Result<Option<String>, Error> {
    let mut table = &luau_data::parse(text)?;
    for name in ["luau", "aliases"] {
        table = match table.get(name) {
            Some(value) => value
                .table()
                .ok_or_else(|| format!("its `{name}` is not a table"))?,
            None if aliases.is_empty() => return Ok(None),
            None => {
                return Ok(Some(luau_data::insert(
                    text,
                    table,
                    &format!("{name} = {{}}"),
                )));
            }
        };
    }
    for field in &table.fields {
        let path = field.value.text();
        let is_ours = path.is_some_and(|path| leads_into(path, folder));
        let mut names = aliases.iter();
        match names.find(|(name, _)| name.eq_ignore_ascii_case(&field.name)) {
            Some((wanted, _)) if !is_ours => return Err(is_taken(&field.name, wanted)),
            Some((name, wanted)) if *name == field.name => {
                if path != Some(wanted) {
                    let wanted = format!("\"{wanted}\"");
                    return Ok(Some(luau_data::replace(text, &field.value.place, &wanted)));
                }
            }
            _ if is_ours => return Ok(Some(luau_data::remove(text, field))),
            _ => {}
        }
    }
    let missing = aliases.iter().find(|(name, _)| table.get(name).is_none());
    Ok(missing.map(|(name, path)| {
        let entry = format!("{} = \"{path}\"", luau_data::key(name));
        luau_data::insert(text, table, &entry)
    }))
}

fn is_taken(name: &str, wanted: &str) -> Error {
    format!(
        "it already has an alias `{name}` for something else. Give the package another name than `{wanted}` in {}",
        manifest::FILE
    )
}

fn parse(text: &str) -> Result<CstRootNode, Error> {
    CstRootNode::parse(text, &ParseOptions::default()).map_err(|error| error.to_string())
}

fn name_of(property: &CstObjectProp) -> String {
    property.decoded_name().unwrap_or_default()
}

fn path_of(property: &CstObjectProp) -> Option<String> {
    let value = property.value()?;
    value.as_string_lit()?.decoded_value().ok()
}

/// `folder` is written as neoc writes it, but whoever has written the alias may have taken a detour, such as `./shop/../`. An
/// absolute path is never one of neoc.
fn leads_into(path: &str, folder: &str) -> bool {
    let is_relative = path.starts_with('.');
    let (path, folder) = (without_detours(path), without_detours(folder));
    is_relative && path.len() > folder.len() && path.starts_with(&folder)
}

/// The parts of a path. A `..` stays only at the start, where nothing is before it.
fn without_detours(path: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts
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
        "shop": "./p/../shop", // also mine
        "shared": "/p/shared",
        "old": "./p/old",
        "older": "./p/../p/older",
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
        "shop": "./p/../shop", // also mine
        "shared": "/p/shared",
        "pears": "./p/pears2",
        "figs": "./p/figs"
    }
}
"#;
        assert_eq!(after, expected);
    }

    #[test]
    fn a_file_of_luau_is_changed_in_the_same_way() {
        let before = r#"-- Mine
return {
	luau = {
		languagemode = "strict",
		aliases = {
			shop = "./shop", -- also mine
			old = "./p/old",
			pears = "./p/pears1",
		},
	},
}
"#;
        let wanted = aliases(&[("pears", "./p/pears2"), ("my-figs", "./p/figs")]);
        let expected = before.replace("\t\t\told = \"./p/old\",\n", "").replace(
            "pears1\",\n",
            "pears2\",\n\t\t\t[\"my-figs\"] = \"./p/figs\",\n",
        );
        assert_eq!(replace_in_luau(before, "./p/", &wanted).unwrap(), expected);

        let new = replace_in_luau("return {}", "./p/", &wanted).unwrap();
        assert!(new.contains("pears = \"./p/pears2\""), "{new}");
        let same = replace_in_luau("return {}", "./p/", &Aliases::new()).unwrap();
        assert_eq!(same, "return {}");
        let taken = aliases(&[("Shop", "./p/shop")]);
        let error = replace_in_luau(before, "./p/", &taken).unwrap_err();
        assert!(error.contains("already has an alias `shop`"));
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
