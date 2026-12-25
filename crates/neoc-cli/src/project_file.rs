//! `neoc.json`, the file in which a project keeps the modules that its scripts load, for whoever runs them to accept:
//!
//!     { "allow": ["@lute/fs", "pears"] }
//!
//! A change keeps what else is in it: the values as they are written, and the order. Only the lines around them are laid
//! out again.

use std::{
    collections::HashSet,
    env, fs, io,
    path::{Path, PathBuf},
};

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::{
    warn,
    whole_file::{change, error_at, read},
};

pub const NAME: &str = "neoc.json";

pub struct ProjectFile {
    /// From the folder in which neoc started.
    path: PathBuf,
    /// A script can go to another folder, where `path` would be another file. `None` if the system does not say, or if
    /// it is too long for it.
    full_path: Option<PathBuf>,
    listed: Vec<String>,
}

impl ProjectFile {
    /// The one in the current folder, or else in the nearest folder around it that has one. If there is none, it is
    /// empty, and written to the current folder once something is added.
    pub fn find() -> Result<Self, String> {
        let current_folder = env::current_dir().unwrap_or_default();
        // A path from the current folder also works where the full one is too long for the system.
        let mut path = PathBuf::from(NAME);
        for _ in current_folder.ancestors() {
            let found = match fs::symlink_metadata(&path) {
                Ok(found) if found.is_file() || found.is_symlink() => read(&path).map(Some),
                Ok(_) => Ok(None),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error),
            };
            match found {
                Ok(Some(text)) => {
                    let listed =
                        allowed_names_in(&text).map_err(|problem| error_at(&path, problem))?;
                    return Ok(Self::new(path, listed));
                }
                Ok(None) => {}
                Err(error) => {
                    // One that nobody can read could list less than those further up. `-A` must still work.
                    let problem = error_at(&path, error);
                    warn(format_args!("{problem}. No {NAME} is used."));
                    break;
                }
            }
            path = Path::new("..").join(path);
        }
        Ok(Self::new(NAME.into(), Vec::new()))
    }

    fn new(path: PathBuf, listed: Vec<String>) -> Self {
        let folder = Path::new(".").join(&path);
        let folder = folder.parent().map(fs::canonicalize);
        let full_path = folder.and_then(Result::ok).map(|folder| folder.join(NAME));
        Self {
            path,
            full_path,
            listed,
        }
    }

    pub fn full_path(&self) -> Result<&Path, String> {
        let path = self.full_path.as_deref();
        path.ok_or_else(|| error_at(&self.path, "the system does not say its full path"))
    }

    /// The full path, or else the other one.
    pub fn shown_path(&self) -> &Path {
        self.full_path.as_deref().unwrap_or(&self.path)
    }

    pub fn listed(&self) -> &[String] {
        &self.listed
    }

    /// Leaves a file that lists the module already as it is, because that one can be only for reading.
    pub fn add(&self, module: &str) -> Result<(), String> {
        let is_listed = |listed: Vec<String>| listed.iter().any(|name| name == module);
        let text = read(self.full_path()?);
        if text.is_ok_and(|text| allowed_names_in(&text).is_ok_and(is_listed)) {
            return Ok(());
        }
        change(self.full_path()?, 0o666, |text| {
            with_allowed(text.unwrap_or("{}"), module)
        })
    }
}

fn allowed_names_in(text: &str) -> Result<Vec<String>, String> {
    Members::parse(text)?.allow()
}

/// The names and values of the object that the file is, in order.
struct Members<'a>(Vec<(String, &'a RawValue)>);

impl<'a> Members<'a> {
    fn parse(text: &'a str) -> Result<Self, String> {
        // An editor on Windows can put this mark in front.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        serde_json::from_str(text).map_err(|error| error.to_string())
    }

    fn allow(&self) -> Result<Vec<String>, String> {
        let mut members = self.0.iter();
        let Some((_, value)) = members.find(|(name, _)| name == "allow") else {
            return Ok(Vec::new());
        };
        serde_json::from_str(value.get()).map_err(|_| {
            r#""allow" must be a list of names of modules, such as ["@lute/fs"]"#.to_owned()
        })
    }
}

impl<'de> Deserialize<'de> for Members<'de> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Members<'de>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut names = HashSet::new();
                let mut members = Vec::new();
                while let Some((name, value)) = map.next_entry::<String, _>()? {
                    if !names.insert(name.clone()) {
                        let problem = format!("`{}` is there twice", name.escape_debug());
                        return Err(serde::de::Error::custom(problem));
                    }
                    members.push((name, value));
                }
                Ok(Members(members))
            }
        }

        deserializer.deserialize_map(Visitor)
    }
}

/// The text of the file with this module in `allow`, which is sorted.
fn with_allowed(text: &str, module: &str) -> Result<String, String> {
    let members = Members::parse(text)?;
    let mut allow = members.allow()?;
    allow.push(module.to_owned());
    allow.sort();
    allow.dedup();
    let allow: Vec<_> = allow
        .iter()
        .map(|name| format!("    {}", json(name)))
        .collect();
    let allow = format!("[\n{}\n  ]", allow.join(",\n"));

    let has_allow = members.0.iter().any(|(name, _)| name == "allow");
    let mut lines = Vec::new();
    for (name, value) in &members.0 {
        let value = if name == "allow" { &allow } else { value.get() };
        lines.push(format!("  {}: {value}", json(name)));
    }
    if !has_allow {
        lines.push(format!("  \"allow\": {allow}"));
    }
    Ok(format!("{{\n{}\n}}\n", lines.join(",\n")))
}

fn json(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_allowed_always_is_added_in_order_and_the_rest_stays() {
        let text =
            r#"{ "name": "shop",  "allow": ["pears", "@lute/fs"], "more": { "b":1, "a": [2] } }"#;
        let expected = r#"{
  "name": "shop",
  "allow": [
    "@lute/fs",
    "@lute/process",
    "pears"
  ],
  "more": { "b":1, "a": [2] }
}
"#;
        assert_eq!(with_allowed(text, "@lute/process").unwrap(), expected);
        assert_eq!(with_allowed(expected, "pears").unwrap(), expected);
    }

    #[test]
    fn a_file_that_is_not_right_is_an_error() {
        for text in [
            "",
            "[]",
            "{",
            "{} {}",
            r#"{ "allow": "pears" }"#,
            r#"{ "allow": [3] }"#,
            r#"{ "allow": [], "allow": ["pears"] }"#,
        ] {
            assert!(with_allowed(text, "pears").is_err(), "{text}");
        }
    }
}
