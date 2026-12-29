use std::collections::{BTreeMap, BTreeSet};

use jsonc_parser::{
    ParseOptions,
    cst::{CstInputValue, CstObjectProp, CstRootNode},
};

use crate::{
    Error,
    luau_data::{self, Field, Table},
    manifest,
    names::ReservedAliases,
    rust_types,
};

/// Where Luau looks for aliases. It takes no folder that has both.
#[derive(Clone, Copy, PartialEq)]
pub enum ConfigurationFile {
    /// The one that neoc writes where there is none.
    Json,
    Luau,
}

impl ConfigurationFile {
    pub const ALL: [Self; 2] = [Self::Json, Self::Luau];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Json => ".luaurc",
            Self::Luau => ".config.luau",
        }
    }

    /// Changes the text of such a file so that these are its aliases that lead into `folder`, and leaves the rest as it is,
    /// comments too.
    ///
    /// `Err` if one of the names is an alias for something else there, or if a `.config.luau` is more than plain data.
    pub fn replace_aliases(
        self,
        text: &str,
        folder: &str,
        aliases: &Aliases,
        reserved: &ReservedAliases,
    ) -> Result<String, Error> {
        let wanted = Wanted::new(folder, aliases, reserved);
        let changed = match self {
            Self::Json => replace_in_json(text, wanted),
            Self::Luau => replace_in_luau(text, wanted),
        }?;
        // Or else the next run would refuse it.
        luau_data::check_parsable(&changed)?;
        Ok(changed)
    }

    /// The names that such a file has aliases for.
    pub fn alias_names(self, text: &str) -> Result<Vec<String>, Error> {
        Ok(match self {
            Self::Json => {
                let object = parse(text)?.object_value();
                let table = object.and_then(|object| object.object_value("aliases"));
                let properties = table.map(|table| table.properties()).unwrap_or_default();
                properties.iter().map(name_of).collect()
            }
            Self::Luau => {
                let file = luau_data::parse(text)?;
                let fields = aliases_in(&file)?.iter();
                fields.map(|field| field.name.clone()).collect()
            }
        })
    }
}

/// Names, without the `@`, and the paths that they stand for.
pub type Aliases = BTreeMap<String, String>;

fn replace_in_json(text: &str, mut wanted: Wanted) -> Result<String, Error> {
    let root = parse(text)?;
    let object = root.object_value_or_create().ok_or("it is not an object")?;
    if object.get("aliases").is_none() && wanted.aliases.is_empty() {
        return Ok(text.to_owned());
    }
    let table = object
        .object_value_or_create("aliases")
        .ok_or("its `aliases` are not an object")?;
    for property in table.properties() {
        match wanted.visit(&name_of(&property), path_of(&property).as_deref())? {
            Change::Nothing => {}
            Change::Remove => property.remove(),
            Change::LeadTo(path) => property.set_value(CstInputValue::String(path.to_owned())),
        }
    }
    for (name, path) in wanted.missing() {
        table.append(name, CstInputValue::String(path.clone()));
    }
    let mut changed = root.to_string();
    if changed != text && !changed.ends_with('\n') {
        changed.push('\n');
    }
    Ok(changed)
}

fn replace_in_luau(text: &str, mut wanted: Wanted) -> Result<String, Error> {
    let mut edits = Vec::new();
    let file = luau_data::parse(text)?;
    for field in aliases_in(&file)? {
        match wanted.visit(&field.name, field.value.text())? {
            Change::Nothing => {}
            Change::Remove => edits.push(luau_data::remove(text, field)),
            Change::LeadTo(path) => {
                edits.push(luau_data::replace(&field.value, format!("\"{path}\"")));
            }
        }
    }
    let mut text = luau_data::apply(text, edits);
    let missing: Vec<_> = wanted
        .missing()
        .map(|(name, path)| format!("{} = \"{path}\"", luau_data::key(name)))
        .collect();
    if missing.is_empty() {
        return Ok(text);
    }
    // At most three rounds: for each of the two tables that is not there, and for what goes into them.
    loop {
        let file = luau_data::parse(&text)?;
        let luau = table_in(&file, "luau")?;
        let (table, name) = match luau {
            None => (&file, "luau"),
            Some(luau) => match table_in(luau, "aliases")? {
                None => (luau, "aliases"),
                Some(aliases) => {
                    return Ok(luau_data::apply(
                        &text,
                        luau_data::insert(&text, aliases, &missing),
                    ));
                }
            },
        };
        let edits = luau_data::insert(&text, table, &[format!("{name} = {{}}")]);
        text = luau_data::apply(&text, edits);
    }
}

/// Empty if a `.config.luau` with this table has none.
fn aliases_in(file: &Table) -> Result<&[Field], Error> {
    let Some(luau) = table_in(file, "luau")? else {
        return Ok(&[]);
    };
    Ok(table_in(luau, "aliases")?.map_or(&[], |table| &table.fields))
}

fn table_in<'a>(table: &'a Table, name: &str) -> Result<Option<&'a Table>, Error> {
    let value = table.get(name).map(|value| {
        let table = value.table();
        table.ok_or_else(|| format!("its `{name}` is not a table"))
    });
    value.transpose()
}

/// What the aliases of one file should be.
struct Wanted<'a> {
    folder: &'a str,
    aliases: &'a Aliases,
    reserved: &'a ReservedAliases,
    /// The names as they are in `aliases`, by what Luau takes for the same.
    names: BTreeMap<String, &'a str>,
    /// Those that the file has.
    found: BTreeSet<&'a str>,
}

/// What an alias in a file needs.
enum Change<'a> {
    Nothing,
    Remove,
    LeadTo(&'a str),
}

impl<'a> Wanted<'a> {
    fn new(folder: &'a str, aliases: &'a Aliases, reserved: &'a ReservedAliases) -> Self {
        let names = aliases.keys();
        Self {
            folder,
            aliases,
            reserved,
            names: names
                .map(|name| (name.to_ascii_lowercase(), name.as_str()))
                .collect(),
            found: BTreeSet::new(),
        }
    }

    /// Returns what an alias of the file needs, and remembers that the file has it. Called for each. `path` is `None` if it is not a text. `Err` if a wanted one has this name, and
    /// this one is not of neoc.
    fn visit(&mut self, name: &str, path: Option<&str>) -> Result<Change<'a>, Error> {
        let is_ours = path.is_some_and(|path| leads_into(path, self.folder));
        let wanted = self.names.get(&name.to_ascii_lowercase()).copied();
        Ok(match wanted {
            Some(wanted) if !is_ours => {
                let advice = if rust_types::is_named(wanted, self.reserved) {
                    "Remove it to use these types".to_owned()
                } else {
                    format!(
                        "Give the package another name than `{wanted}` in {}",
                        manifest::FILE
                    )
                };
                return Err(format!(
                    "it already has an alias `{name}` for something else. {advice}"
                ));
            }
            Some(wanted) if wanted == name => {
                self.found.insert(wanted);
                let wanted_path = &self.aliases[wanted];
                if path == Some(wanted_path) {
                    Change::Nothing
                } else {
                    Change::LeadTo(wanted_path)
                }
            }
            _ if is_ours => Change::Remove,
            _ => Change::Nothing,
        })
    }

    /// Those that the file does not have, once [`Self::visit`] has seen all that it has.
    fn missing(&self) -> impl Iterator<Item = (&'a String, &'a String)> {
        let aliases = self.aliases.iter();
        aliases.filter(|(name, _)| !self.found.contains(name.as_str()))
    }
}

fn parse(text: &str) -> Result<CstRootNode, Error> {
    luau_data::check_parsable(text)?;
    let root = CstRootNode::parse(text, &ParseOptions::default());
    let root = root.map_err(|error| error.to_string())?;
    let object = root.object_value();
    let properties = object.map(|object| object.properties()).unwrap_or_default();
    let tables = properties
        .iter()
        .filter(|property| name_of(property) == "aliases");
    if tables.count() > 1 {
        return Err("it has `aliases` twice".to_owned());
    }
    Ok(root)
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

    fn of_neoc() -> ReservedAliases {
        ReservedAliases::parse(neoc_packages::installer::NEOC_ALIASES).unwrap()
    }

    fn replace(file: ConfigurationFile, text: &str, aliases: &Aliases) -> Result<String, Error> {
        file.replace_aliases(text, "./p/", aliases, &of_neoc())
    }

    /// Or else the next run would refuse what this one has written.
    #[test]
    fn a_file_does_not_become_too_large() {
        let aliases = aliases(&[("pears", "./neoc_packages/pears")]);
        for (file, start) in [
            (ConfigurationFile::Json, "{} //"),
            (ConfigurationFile::Luau, "return {} --"),
        ] {
            let text = |length| format!("{start}{}", "x".repeat(length));
            let fits = text((1 << 20) - 200);
            assert!(
                file.replace_aliases(&fits, "./neoc_packages/", &aliases, &of_neoc())
                    .is_ok()
            );
            let nearly_too_large = text((1 << 20) - start.len());
            let error =
                file.replace_aliases(&nearly_too_large, "./neoc_packages/", &aliases, &of_neoc());
            assert!(error.unwrap_err().contains("larger than"));
        }
    }

    fn aliases(pairs: &[(&str, &str)]) -> Aliases {
        pairs
            .iter()
            .map(|(name, path)| ((*name).to_owned(), (*path).to_owned()))
            .collect()
    }

    #[test]
    fn a_file_that_has_its_aliases_twice_is_refused() {
        for (file, text) in [
            (
                ConfigurationFile::Json,
                r#"{ "aliases": { "a": "./a" }, "aliases": { "b": "./b" } }"#,
            ),
            (
                ConfigurationFile::Luau,
                r#"return { luau = { aliases = { a = "./a" }, aliases = { b = "./b" } } }"#,
            ),
        ] {
            let error = file.replace_aliases(text, "./neoc_packages/", &Aliases::new(), &of_neoc());
            assert!(error.unwrap_err().contains("twice"));
            assert!(file.alias_names(text).unwrap_err().contains("twice"));
        }
    }

    #[test]
    fn a_new_file_has_only_the_aliases() {
        let text = replace(
            ConfigurationFile::Json,
            "",
            &aliases(&[("pears", "./p/pears")]),
        )
        .unwrap();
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
            ConfigurationFile::Json,
            before,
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
        assert_eq!(
            replace(ConfigurationFile::Luau, before, &wanted).unwrap(),
            expected
        );

        let new = replace(ConfigurationFile::Luau, "return {}", &wanted).unwrap();
        assert!(new.contains("pears = \"./p/pears2\""), "{new}");
        let same = replace(ConfigurationFile::Luau, "return {}", &Aliases::new()).unwrap();
        assert_eq!(same, "return {}");
        let taken = aliases(&[("Shop", "./p/shop")]);
        let error = replace(ConfigurationFile::Luau, before, &taken).unwrap_err();
        assert!(error.contains("already has an alias `shop`"));
    }

    #[test]
    fn nothing_changes_without_a_reason() {
        for text in ["", "{}", "{ \"aliases\": { \"a\": \"./a\" } }"] {
            assert_eq!(
                replace(ConfigurationFile::Json, text, &Aliases::new()).unwrap(),
                text
            );
        }
    }

    #[test]
    fn an_alias_of_the_project_is_not_replaced() {
        let error = replace(
            ConfigurationFile::Json,
            r#"{"aliases": {"Pears": "./mine"}}"#,
            &aliases(&[("pears", "./p/pears")]),
        );
        assert!(error.unwrap_err().contains("already has an alias `Pears`"));
    }

    #[test]
    fn a_broken_file_is_an_error() {
        for text in ["{", "[]", r#"{"aliases": 1}"#] {
            assert!(
                replace(ConfigurationFile::Json, text, &aliases(&[("a", "./p/a")])).is_err(),
                "{text}"
            );
        }
    }
}
