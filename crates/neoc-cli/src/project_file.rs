//! `neoc.json`, the file in which a project keeps the modules that its scripts load, for whoever runs them to accept:
//!
//!     { "allow": ["@lute/fs", "pears"] }
//!
//! A change keeps what else is in it: the values as they are written, and the order. Only the lines around them are laid
//! out again.

use std::{
    collections::HashSet,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::whole_file::{change, error_at};

pub const NAME: &str = "neoc.json";

pub struct ProjectFile {
    /// From the folder in which neoc started.
    path: PathBuf,
    /// A script can go to another folder, where `path` would be another file. `None` if the system does not say, or if
    /// it is too long for it.
    full_path: Option<PathBuf>,
    allowed: Vec<String>,
}

impl ProjectFile {
    /// The one in the current folder, or else in the nearest folder around it that has one. If there is none, it is
    /// empty, and written to the current folder once something is added.
    pub fn find() -> Result<Self, String> {
        let current_folder = env::current_dir().unwrap_or_default();
        // A path from the current folder also works where the full one is too long for the system.
        let mut path = PathBuf::from(NAME);
        for _ in current_folder.ancestors() {
            let is_here = match fs::symlink_metadata(&path) {
                Ok(found) => found.is_file() || found.is_symlink(),
                Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                Err(error) => {
                    // One that nobody can see could allow less than those further up.
                    let _ = writeln!(
                        io::stderr(),
                        "warning: {}. No {NAME} is used.",
                        error_at(&path, error)
                    );
                    break;
                }
            };
            if is_here {
                let text = read(&path).map_err(|error| error_at(&path, error))?;
                let allowed = Members::parse(&text).and_then(|members| members.allow());
                let allowed = allowed.map_err(|problem| error_at(&path, problem))?;
                return Ok(Self::new(path, allowed));
            }
            path = Path::new("..").join(path);
        }
        Ok(Self::new(NAME.into(), Vec::new()))
    }

    fn new(path: PathBuf, allowed: Vec<String>) -> Self {
        let folder = Path::new(".").join(&path);
        let folder = folder.parent().map(fs::canonicalize);
        let full_path = folder.and_then(Result::ok).map(|folder| folder.join(NAME));
        Self {
            path,
            full_path,
            allowed,
        }
    }

    pub fn full_path(&self) -> Result<&Path, String> {
        let path = self.full_path.as_deref();
        path.ok_or_else(|| error_at(&self.path, "the system does not say its full path"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn allowed(&self) -> &[String] {
        &self.allowed
    }

    pub fn add(&self, module: &str) -> Result<(), String> {
        change(self.full_path()?, |text| {
            with_allowed(text.unwrap_or("{}"), module)
        })
    }
}

/// A link can lead to a device that never ends, or to a pipe that waits for ever. No script runs yet, so the file stays
/// the one that was looked at.
fn read(path: &Path) -> io::Result<String> {
    const LARGEST: u64 = 1_000_000;
    let found = fs::metadata(path)?;
    if !found.is_file() || found.len() > LARGEST {
        return Err(io::Error::other(
            "this is no file, or one of over a megabyte",
        ));
    }
    fs::read_to_string(path)
}

/// The names and values of the object that the file is, in order.
struct Members<'a>(Vec<(String, &'a RawValue)>);

impl<'a> Members<'a> {
    fn parse(text: &'a str) -> Result<Self, String> {
        // An editor on Windows can put this mark in front.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut deserializer = serde_json::Deserializer::from_str(text);
        let members = Self::deserialize(&mut deserializer).map_err(|error| error.to_string())?;
        deserializer.end().map_err(|error| error.to_string())?;
        Ok(members)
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
