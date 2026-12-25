//! `neoc.json`, the file in which a project keeps the modules that its scripts are allowed to load:
//!
//!     { "allow": ["@lute/fs", "pears"] }
//!
//! What else is in it stays as it is written, and in its order.

use std::{
    collections::HashSet,
    env,
    error::Error,
    fmt::Display,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use serde::Deserialize;
use serde_json::value::RawValue;

pub const NAME: &str = "neoc.json";

pub struct ProjectFile {
    path: PathBuf,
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
                        at(&path, error)
                    );
                    break;
                }
            };
            if is_here {
                let text = fs::read_to_string(&path).map_err(|error| at(&path, error))?;
                let allowed = Members::parse(&text).and_then(|members| members.allow());
                let allowed = allowed.map_err(|problem| at(&path, problem))?;
                return Ok(Self { path, allowed });
            }
            path = Path::new("..").join(path);
        }
        Ok(Self {
            path: NAME.into(),
            allowed: Vec::new(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn allowed(&self) -> &[String] {
        &self.allowed
    }

    /// Reads the file again first, so that what somebody else has changed since stays. The new text is complete before
    /// it takes the place of the old one.
    pub fn allow_always(&self, module: &str) -> Result<(), String> {
        let draft = Draft::new(&self.path)?;
        let change = || -> Result<(), Box<dyn Error>> {
            let is_link = fs::symlink_metadata(&self.path).is_ok_and(|found| found.is_symlink());
            if is_link {
                return Err("neoc does not write to where a link leads".into());
            }
            let mut text = "{}".to_owned();
            // Also open for writing, because a file that is only for reading must stay as it is.
            match File::options().read(true).write(true).open(&self.path) {
                Ok(mut file) => {
                    text.clear();
                    file.read_to_string(&mut text)?;
                    draft.file.set_permissions(file.metadata()?.permissions())?;
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            (&draft.file).write_all(with_allowed(&text, module)?.as_bytes())?;
            draft.file.sync_all()?;
            Ok(fs::rename(&draft.path, &self.path)?)
        };
        change().map_err(|problem| at(&self.path, problem))
    }
}

/// The next text of the file, next to it. While it is there, no other `neoc` changes the file.
struct Draft {
    path: PathBuf,
    file: File,
}

impl Draft {
    /// Waits up to a second for another `neoc`.
    fn new(of: &Path) -> Result<Self, String> {
        let path = of.with_extension("json.new");
        let mut tries = 0;
        loop {
            match File::create_new(&path) {
                Ok(file) => return Ok(Self { path, file }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    tries += 1;
                    if tries > 100 {
                        let problem = "another neoc is writing it. If none is, delete this file";
                        return Err(at(&path, problem));
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(at(&path, error)),
            }
        }
    }
}

impl Drop for Draft {
    /// Nothing is left to remove once it has taken the place of the file.
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn at(path: &Path, problem: impl Display) -> String {
    format!("{}: {problem}", path.display())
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
                        let problem = format!("`{name}` is there twice");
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
    fn the_file_is_replaced_as_a_whole_by_one_at_a_time() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(NAME);
        let modules = ["a", "b", "c", "d", "e", "f"];
        thread::scope(|scope| {
            for module in modules {
                let file = ProjectFile {
                    path: path.clone(),
                    allowed: Vec::new(),
                };
                scope.spawn(move || file.allow_always(module).unwrap());
            }
        });
        let text = fs::read_to_string(&path).unwrap();
        let allowed = Members::parse(&text).unwrap().allow().unwrap();
        assert_eq!(allowed, modules);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_not_followed() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(NAME);
        std::os::unix::fs::symlink(dir.path().join("elsewhere"), &path).unwrap();
        let file = ProjectFile {
            path,
            allowed: Vec::new(),
        };
        assert!(file.allow_always("pears").unwrap_err().contains("link"));
        assert!(!dir.path().join("elsewhere").exists());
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
