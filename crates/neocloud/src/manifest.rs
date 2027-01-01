//! The `neocloud.json` of an app. An app that has one gets only the modules that it names there. One without is a program for Lute's server.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::{
    app::{AppFiles, MAIN, Name},
    kv_store::REGISTRY_OWNER,
};

/// At the top of an app.
pub const FILE: &str = "neocloud.json";

/// What an app can name in `apis`, as scripts `require` it.
const OFFERED: [&str; 9] = [
    "@neocloud/env",
    "@neocloud/http",
    "@neocloud/json",
    "@neocloud/kv",
    "@neocloud/log",
    "@neocloud/sql",
    "@neocloud/unicode",
    "@neocloud/url",
    "@neocloud/uuid",
];

/// The only resource that an app can have or name in `resource_allowlist`.
pub const REGISTRY: &str = "kv://apps/registry";

/// The fields that only people and other programs read.
const ABOUT: [&str; 3] = ["$schema", "description", "name"];

/// In bytes, as the log has it.
const LONGEST_VERSION: usize = 64;
pub const MOST_VARS: usize = 64;
/// In bytes.
const LONGEST_VAR_NAME: usize = 64;
pub const LONGEST_VAR: usize = 4 << 10;

#[derive(Clone)]
pub struct Manifest {
    /// The app that this is for, if it says so.
    pub app: Option<Name>,
    /// What the app says about itself. It has nothing to do with the versions that the server counts.
    pub version: Option<String>,
    /// What scripts read with `@neocloud/env`. An app can have some that it does not read, because tools add them.
    pub vars: BTreeMap<String, String>,
    /// Whether `vars` has values of an operator, which can be in any message of the app. No file says this, only [`crate::policy::Policy::prepare`].
    pub hides_messages: bool,
    /// Whether scripts may ask for [`REGISTRY`]. It takes its owner to share it, too.
    pub uses_registry: bool,
    /// Whether the app has declared [`REGISTRY`] as its own, which only one can.
    pub owns_registry: bool,
    /// The file that runs first, by its path in the app.
    pub entry: String,
    /// Of [`OFFERED`].
    apis: Vec<&'static str>,
}

impl Manifest {
    /// `None` if there is none. Anything in it that this NeoCloud does not have is an error, so that no app starts with less than it asks for.
    pub fn read(files: &AppFiles) -> Result<Option<Self>, String> {
        let manifest = files.get(FILE).map(|content| Self::parse(content, files));
        manifest
            .transpose()
            .map_err(|problem| format!("{FILE}: {problem}"))
    }

    fn parse(content: &[u8], files: &AppFiles) -> Result<Self, String> {
        let content: Value = serde_json::from_slice(content).map_err(|error| error.to_string())?;
        let Value::Object(fields) = content else {
            return Err("it is no JSON object".to_owned());
        };
        let mut manifest = Self {
            app: None,
            version: None,
            vars: BTreeMap::new(),
            hides_messages: false,
            uses_registry: false,
            owns_registry: false,
            entry: MAIN.to_owned(),
            apis: Vec::new(),
        };
        for (name, value) in fields {
            match name.as_str() {
                "app" => manifest.app = Some(Name::new(text(&name, &value)?)?),
                "entry" => manifest.entry = text(&name, &value)?.to_owned(),
                "apis" => manifest.apis = apis(&value)?,
                "version" => manifest.version = Some(version(&value)?),
                "vars" => manifest.vars = vars(&value)?,
                "resources" => manifest.owns_registry = declares_registry(&value)?,
                "resource_allowlist" => manifest.uses_registry = allows_registry(&value)?,
                about if ABOUT.contains(&about) => {}
                _ if is_empty(&value) => {}
                _ => return Err(format!("this NeoCloud does not support `{name}`")),
            }
        }
        check_entry(&manifest.entry, files)?;
        manifest.check_registry()?;
        Ok(manifest)
    }

    fn check_registry(&self) -> Result<(), String> {
        let app = self.app.as_ref().map(Name::to_string);
        let is_owner = app.as_deref() == Some(REGISTRY_OWNER);
        if self.owns_registry && !is_owner {
            return Err(format!(
                "only the app `{REGISTRY_OWNER}` can have `{REGISTRY}` in `resources`, and `app` must name it"
            ));
        }
        if is_owner && self.uses_registry && !self.owns_registry {
            return Err(format!(
                "`{REGISTRY_OWNER}` must have `{REGISTRY}` in `resources` to use it"
            ));
        }
        Ok(())
    }

    /// The modules that the app gets, by their names in [`OFFERED`].
    pub fn apis(&self) -> &[&'static str] {
        &self.apis
    }

    /// Whether the app gets this module, by its name in [`OFFERED`].
    pub fn grants(&self, module: &str) -> bool {
        self.apis.contains(&module)
    }

    /// All that [`Self::grants`] is true for. One can come twice.
    pub fn modules(&self) -> impl Iterator<Item = &'static str> {
        self.apis.iter().copied()
    }

    /// Whether scripts of the app with this name get [`REGISTRY`]. No entry of `apis` gives them that. The owner also has to declare it, and a manifest
    /// without `app` cannot.
    pub fn grants_registry(&self, app: &Name) -> bool {
        self.uses_registry && (self.owns_registry || app.to_string() != REGISTRY_OWNER)
    }
}

/// Whether an app could get this module by naming it.
pub fn is_offered(module: &str) -> bool {
    offered(module).is_some()
}

/// This module as [`OFFERED`] has it. Only the spelling with `@neocloud/` is there.
pub fn offered(module: &str) -> Option<&'static str> {
    OFFERED.into_iter().find(|offered| *offered == module)
}

pub fn is_var_name(name: &str) -> bool {
    let is_allowed = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    (1..=LONGEST_VAR_NAME).contains(&name.len())
        && name.bytes().all(is_allowed)
        && !name.starts_with(|first: char| first.is_ascii_digit())
}

fn text<'a>(name: &str, value: &'a Value) -> Result<&'a str, String> {
    value
        .as_str()
        .ok_or_else(|| format!("`{name}` must be a text"))
}

fn object<'a>(name: &str, value: &'a Value) -> Result<&'a Map<String, Value>, String> {
    value
        .as_object()
        .ok_or_else(|| format!("`{name}` must be an object"))
}

fn version(value: &Value) -> Result<String, String> {
    let version = text("version", value)?;
    if version.len() > LONGEST_VERSION {
        return Err(format!("`version` may have {LONGEST_VERSION} bytes"));
    }
    Ok(version.to_owned())
}

fn vars(value: &Value) -> Result<BTreeMap<String, String>, String> {
    let vars = object("vars", value)?;
    if vars.len() > MOST_VARS {
        return Err(format!("`vars` may have {MOST_VARS} variables"));
    }
    let vars = vars.iter().map(|(name, value)| {
        if !is_var_name(name) {
            return Err(format!(
                "`{}` is no name for a variable: it takes up to {LONGEST_VAR_NAME} English letters, digits and `_`, and no digit first",
                name.escape_debug()
            ));
        }
        let value = text(&format!("vars.{name}"), value)?;
        if value.len() > LONGEST_VAR {
            return Err(format!("`vars.{name}` may have {LONGEST_VAR} bytes"));
        }
        Ok((name.clone(), value.to_owned()))
    });
    vars.collect()
}

/// Whether [`REGISTRY`] is there. Any other resource is an error.
fn declares_registry(value: &Value) -> Result<bool, String> {
    let mut is_there = false;
    for (kind, resources) in object("resources", value)? {
        if is_empty(resources) {
            continue;
        }
        for (name, resource) in object(&format!("resources.{}", kind.escape_debug()), resources)? {
            if kind != "kv" || name != "registry" {
                let (kind, name) = (kind.escape_debug(), name.escape_debug());
                return Err(format!(
                    "this NeoCloud does not support `resources.{kind}.{name}`"
                ));
            }
            check_registry_fields(resource)?;
            is_there = true;
        }
    }
    Ok(is_there)
}

/// Without `share`, no other app gets it.
fn check_registry_fields(resource: &Value) -> Result<(), String> {
    for (name, value) in object("resources.kv.registry", resource)? {
        if name != "share" {
            let name = name.escape_debug();
            return Err(format!(
                "this NeoCloud does not support `resources.kv.registry.{name}`"
            ));
        }
        let is_name = |name: &Value| name.as_str().is_some_and(|name| Name::new(name).is_ok());
        let is_share = match value {
            Value::String(all) => all == "*",
            Value::Array(names) => names.iter().all(is_name),
            _ => false,
        };
        if !is_share {
            return Err(
                "`resources.kv.registry.share` must be `*` or a list of the names of apps"
                    .to_owned(),
            );
        }
    }
    Ok(())
}

/// Whether [`REGISTRY`] is there. Any other URI is an error, also one that means the same.
fn allows_registry(value: &Value) -> Result<bool, String> {
    let wrong = || "`resource_allowlist` must be a list of texts".to_owned();
    let uris = value.as_array().ok_or_else(wrong)?;
    for uri in uris {
        let uri = uri.as_str().ok_or_else(wrong)?;
        if uri != REGISTRY {
            return Err(format!(
                "this NeoCloud does not offer `{}`, only `{REGISTRY}`",
                uri.escape_debug()
            ));
        }
    }
    Ok(!uris.is_empty())
}

/// Such a field asks for nothing.
fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    }
}

/// Each can be written in two ways: `neocloud:http` is `@neocloud/http`.
fn apis(value: &Value) -> Result<Vec<&'static str>, String> {
    let wrong = || "`apis` must be a list of texts".to_owned();
    let apis = value.as_array().ok_or_else(wrong)?.iter();
    apis.map(|api| {
        let api = api.as_str().ok_or_else(wrong)?;
        let name = api
            .strip_prefix("neocloud:")
            .or_else(|| api.strip_prefix("@neocloud/"));
        let mut offered = OFFERED.into_iter();
        let module = offered.find(|module| module.strip_prefix("@neocloud/") == name);
        module.ok_or_else(|| {
            let offered = OFFERED.map(|module| format!("`{module}`")).join(", ");
            format!(
                "this NeoCloud does not offer `{}`, only {offered}",
                api.escape_debug()
            )
        })
    })
    .collect()
}

fn check_entry(entry: &str, files: &AppFiles) -> Result<(), String> {
    let is_luau = entry.ends_with(".luau") || entry.ends_with(".lua");
    let is_inside = entry
        .split('/')
        .all(|part| !matches!(part, "" | "." | ".."));
    // What is in there is for everyone to read.
    let is_public = entry.starts_with(crate::assets::FOLDER);
    if !is_luau || !is_inside || is_public {
        return Err(format!(
            "`entry` must be the path of a Luau file in the app and not in `{}`, such as `{MAIN}`",
            crate::assets::FOLDER
        ));
    }
    if files.get(entry).is_none() {
        return Err(format!("there is no `{entry}`, which `entry` names"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn read(manifest: &str) -> Result<Option<Manifest>, String> {
        let files = [
            (FILE, manifest),
            (MAIN, ""),
            ("src/app.luau", ""),
            ("public/app.luau", ""),
            ("notes.txt", ""),
        ];
        let files = files.map(|(path, content)| (path.to_owned(), content.as_bytes().to_vec()));
        Manifest::read(&AppFiles::from(BTreeMap::from(files)))
    }

    #[test]
    fn both_spellings_are_one_api() {
        for apis in [
            r#"["neocloud:http"]"#,
            r#"["@neocloud/http"]"#,
            r#"["neocloud:http", "@neocloud/http"]"#,
        ] {
            let manifest = read(&format!(r#"{{ "apis": {apis} }}"#)).unwrap().unwrap();
            assert!(manifest.grants("@neocloud/http"), "{apis}");
            assert!(!manifest.grants("@neocloud/json"), "{apis}");
            assert_eq!(manifest.entry, MAIN);
        }
    }

    #[test]
    fn an_app_can_name_each_api_in_both_spellings() {
        for module in OFFERED {
            let short = module.replace("@neocloud/", "neocloud:");
            for name in [module, &short] {
                let manifest = read(&format!(r#"{{ "apis": ["{name}"] }}"#));
                let manifest = manifest.unwrap().unwrap();
                for other in OFFERED {
                    assert_eq!(manifest.grants(other), other == module, "{name} {other}");
                }
            }
        }
    }

    #[test]
    fn a_manifest_without_apis_grants_nothing() {
        for manifest in ["{}", r#"{ "apis": [] }"#] {
            let manifest = read(manifest).unwrap().unwrap();
            assert!(!OFFERED.iter().any(|module| manifest.grants(module)));
        }
        let files = AppFiles::from(BTreeMap::from([(MAIN.to_owned(), Vec::new())]));
        assert!(Manifest::read(&files).unwrap().is_none());
    }

    #[test]
    fn what_asks_for_nothing_is_taken() {
        let manifest = r#"{ "app": "notes", "name": "Notes", "version": "1", "description": "", "entry": "src/app.luau", "resources": {}, "resource_allowlist": [] }"#;
        let manifest = read(manifest).unwrap().unwrap();
        assert_eq!(manifest.app, Some(Name::new("notes").unwrap()));
        assert_eq!(manifest.entry, "src/app.luau");
    }

    #[test]
    fn an_app_can_name_its_settings_and_the_registry() {
        // That of the desktop.
        let desktop = r#"{
            "app": "apps",
            "version": "0.0.0-dev",
            "apis": ["neocloud:http"],
            "resources": { "kv": { "registry": { "share": "*" } } },
            "resource_allowlist": ["kv://apps/registry"]
        }"#;
        let desktop = read(desktop).unwrap().unwrap();
        assert!(desktop.owns_registry && desktop.uses_registry);
        assert!(!desktop.grants("@neocloud/kv"));
        assert_eq!(desktop.version.as_deref(), Some("0.0.0-dev"));

        let notes = r#"{
            "app": "notes",
            "apis": ["neocloud:env", "@neocloud/kv", "neocloud:log"],
            "vars": { "NAMESPACE": "main", "_empty": "" },
            "resource_allowlist": ["kv://apps/registry"]
        }"#;
        let notes = read(notes).unwrap().unwrap();
        assert!(!notes.owns_registry && notes.uses_registry);
        for module in ["@neocloud/env", "@neocloud/kv", "@neocloud/log"] {
            assert!(notes.grants(module), "{module}");
        }
        assert_eq!(notes.vars["NAMESPACE"], "main");
        assert_eq!(notes.vars["_empty"], "");
        assert_eq!(notes.version, None);

        for share in [r#"{}"#, r#"{ "share": [] }"#, r#"{ "share": ["notes"] }"#] {
            let manifest = format!(
                r#"{{ "app": "apps", "resources": {{ "kv": {{ "registry": {share} }} }} }}"#
            );
            assert!(read(&manifest).unwrap().unwrap().owns_registry, "{share}");
        }
        let empty = r#"{ "app": "notes", "resources": { "kv": {}, "sql": {} }, "vars": {} }"#;
        assert!(!read(empty).unwrap().unwrap().owns_registry);
    }

    #[test]
    fn only_the_allowlist_grants_the_registry() {
        let allowlist = r#"{ "resource_allowlist": ["kv://apps/registry"] }"#;
        let kv = r#"{ "apis": ["neocloud:kv"] }"#;
        let desktop = r#"{
            "app": "apps",
            "resources": { "kv": { "registry": {} } },
            "resource_allowlist": ["kv://apps/registry"]
        }"#;
        let only_owns = r#"{ "app": "apps", "resources": { "kv": { "registry": {} } } }"#;
        for (app, manifest, is_granted) in [
            ("notes", allowlist, true),
            ("notes", kv, false),
            ("notes", "{}", false),
            ("apps", desktop, true),
            ("apps", only_owns, false),
            // It does not say that it is the owner.
            ("apps", allowlist, false),
        ] {
            let read = read(manifest).unwrap().unwrap();
            let app = Name::new(app).unwrap();
            assert_eq!(read.grants_registry(&app), is_granted, "{app} {manifest}");
            assert_eq!(read.grants("@neocloud/kv"), manifest == kv, "{manifest}");
        }
    }

    #[test]
    fn settings_have_limits() {
        let of_vars = |vars: BTreeMap<String, String>| {
            read(&serde_json::json!({ "vars": vars }).to_string()).map(drop)
        };
        let var = |name: String, value: String| BTreeMap::from([(name, value)]);
        let numbered = |count| (0..count).map(|number| (format!("V{number}"), String::new()));
        let [name, value] = [LONGEST_VAR_NAME, LONGEST_VAR].map(|size| "a".repeat(size));
        assert!(of_vars(var(name.clone(), value.clone())).is_ok());
        assert!(of_vars(var(format!("{name}a"), String::new())).is_err());
        assert!(of_vars(var("a".to_owned(), format!("{value}a"))).is_err());
        assert!(of_vars(numbered(MOST_VARS).collect()).is_ok());
        assert!(of_vars(numbered(MOST_VARS + 1).collect()).is_err());
        let version = "a".repeat(LONGEST_VERSION);
        assert!(read(&format!(r#"{{ "version": "{version}" }}"#)).is_ok());
        assert!(read(&format!(r#"{{ "version": "{version}a" }}"#)).is_err());
    }

    #[test]
    fn anything_else_is_refused_with_what_is_wrong() {
        for (manifest, problem) in [
            ("", "EOF while parsing"),
            ("{", "EOF while parsing"),
            ("[]", "it is no JSON object"),
            (r#"{ "app": "No" }"#, "`No` is no name for an app"),
            (r#"{ "app": 1 }"#, "`app` must be a text"),
            (r#"{ "apis": "neocloud:http" }"#, "`apis` must be a list"),
            (r#"{ "apis": [1] }"#, "`apis` must be a list"),
            (
                r#"{ "apis": ["neocloud:cron"] }"#,
                "does not offer `neocloud:cron`",
            ),
            (
                r#"{ "apis": ["@neoc/json"] }"#,
                "does not offer `@neoc/json`",
            ),
            (r#"{ "apis": ["@lute/net"] }"#, "does not offer `@lute/net`"),
            (r#"{ "apis": ["http"] }"#, "does not offer `http`"),
            (r#"{ "apis": ["neocloud:"] }"#, "does not offer `neocloud:`"),
            (
                r#"{ "apis": ["@NeoCloud/http"] }"#,
                "does not offer `@NeoCloud/http`",
            ),
            (
                r#"{ "apis": ["kv://apps/registry"] }"#,
                "does not offer `kv://apps/registry`",
            ),
            (
                r#"{ "apis": ["@kv/apps/registry"] }"#,
                "does not offer `@kv/apps/registry`",
            ),
            (r#"{ "version": 1 }"#, "`version` must be a text"),
            (r#"{ "vars": ["A"] }"#, "`vars` must be an object"),
            (r#"{ "vars": { "A": 1 } }"#, "`vars.A` must be a text"),
            (r#"{ "vars": { "1A": "" } }"#, "`1A` is no name"),
            (r#"{ "vars": { "": "" } }"#, "`` is no name"),
            (
                r#"{ "resource_allowlist": "kv://apps/registry" }"#,
                "`resource_allowlist` must be a list",
            ),
            (
                r#"{ "resource_allowlist": ["kv://apps/registry", "ipc://skills/list"] }"#,
                "does not offer `ipc://skills/list`",
            ),
            (
                r#"{ "resource_allowlist": ["kv://notes/registry"] }"#,
                "does not offer `kv://notes/registry`",
            ),
            (
                r#"{ "app": "apps", "resource_allowlist": ["kv://apps/registry"] }"#,
                "must have `kv://apps/registry` in `resources`",
            ),
            (
                r#"{ "app": "notes", "resources": { "kv": { "registry": {} } } }"#,
                "only the app `apps`",
            ),
            (
                r#"{ "resources": { "kv": { "registry": {} } } }"#,
                "only the app `apps`",
            ),
            (
                r#"{ "app": "apps", "resources": { "kv": { "other": {} } } }"#,
                "does not support `resources.kv.other`",
            ),
            (
                r#"{ "app": "apps", "resources": { "sql": { "registry": {} } } }"#,
                "does not support `resources.sql.registry`",
            ),
            (
                r#"{ "app": "apps", "resources": { "kv": { "registry": { "share": "notes" } } } }"#,
                "must be `*` or a list",
            ),
            (
                r#"{ "app": "apps", "resources": { "kv": { "registry": { "share": ["*"] } } } }"#,
                "must be `*` or a list",
            ),
            (
                r#"{ "app": "apps", "resources": { "kv": { "registry": { "read_only": true } } } }"#,
                "does not support `resources.kv.registry.read_only`",
            ),
            (
                r#"{ "exports": { "a": {} } }"#,
                "does not support `exports`",
            ),
            (r#"{ "entry": "other.luau" }"#, "there is no `other.luau`"),
            (r#"{ "entry": "../main.luau" }"#, "`entry` must be the path"),
            (r#"{ "entry": "/main.luau" }"#, "`entry` must be the path"),
            (r#"{ "entry": "notes.txt" }"#, "`entry` must be the path"),
            (
                r#"{ "entry": "public/app.luau" }"#,
                "`entry` must be the path",
            ),
        ] {
            let error = read(manifest).err().unwrap_or_default();
            assert!(
                error.starts_with("neocloud.json: ") && error.contains(problem),
                "{manifest}: {error}"
            );
        }
    }
}
