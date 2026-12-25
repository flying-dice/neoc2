//! Which modules a person has accepted from which `neoc.json`. It is kept with that person's own configuration, because
//! whoever wrote a project could write anything into the project. So nothing in a project may say where this is.

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs, io,
    path::{Path, PathBuf},
};

use crate::whole_file::{change, error_at};

/// By the real path of each `neoc.json`.
type Accepted = BTreeMap<String, BTreeSet<String>>;

/// Where the answers are kept: in the folder for configuration that the XDG convention names, or on Windows in
/// `%APPDATA%`.
pub fn store() -> Result<PathBuf, String> {
    let folder = |variable| {
        let folder = env::var_os(variable).map(PathBuf::from);
        // One from the current folder could be in the project.
        folder.filter(|folder| folder.is_absolute())
    };
    let home = || env::home_dir().filter(|home| home.is_absolute());
    let configuration = folder("XDG_CONFIG_HOME")
        .or_else(|| folder("APPDATA").filter(|_| cfg!(windows)))
        .or_else(|| Some(home()?.join(".config")));
    let configuration = configuration.ok_or("there is no home folder to remember an answer in")?;
    Ok(configuration.join("neoc").join("trust.json"))
}

/// The names that were accepted from this file.
pub fn accepted_from(store: &Path, project_file: &Path) -> Result<BTreeSet<String>, String> {
    // Nothing can be kept for a file without a key, so there is nothing to find either.
    let Ok(key) = key(project_file) else {
        return Ok(BTreeSet::new());
    };
    let text = match fs::read_to_string(store) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        other => other.map_err(|error| error_at(store, error))?,
    };
    let mut accepted = parse(&text).map_err(|problem| error_at(store, problem))?;
    Ok(accepted.remove(&key).unwrap_or_default())
}

pub fn accept(store: &Path, project_file: &Path, names: &[&str]) -> Result<(), String> {
    let key = key(project_file)?;
    if let Some(folder) = store.parent() {
        fs::create_dir_all(folder).map_err(|error| error_at(folder, error))?;
    }
    change(store, |text| {
        let mut accepted = parse(text.unwrap_or("{}"))?;
        let names = names.iter().map(|&name| name.to_owned());
        accepted.entry(key).or_default().extend(names);
        let text = serde_json::to_string_pretty(&accepted).map_err(|error| error.to_string())?;
        Ok(text + "\n")
    })
}

fn parse(text: &str) -> Result<Accepted, String> {
    serde_json::from_str(text).map_err(|error| error.to_string())
}

/// Fails for a path that is too long for the system, or that JSON cannot hold.
fn key(project_file: &Path) -> Result<String, String> {
    let path = fs::canonicalize(project_file).map_err(|error| error_at(project_file, error))?;
    let path = path.into_os_string().into_string();
    path.map_err(|_| error_at(project_file, "its path is not UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_accepted_counts_for_that_file_only() {
        let dir = tempfile::TempDir::new().unwrap();
        let store = dir.path().join("neoc/trust.json");
        let [shop, other] = ["shop.json", "other.json"].map(|name| dir.path().join(name));
        for file in [&shop, &other] {
            fs::write(file, "{}").unwrap();
        }
        assert!(accepted_from(&store, &shop).unwrap().is_empty());
        accept(&store, &shop, &["pears"]).unwrap();
        accept(&store, &shop, &["@lute/fs", "pears"]).unwrap();
        let accepted = accepted_from(&store, &shop).unwrap();
        assert!(accepted.iter().eq(["@lute/fs", "pears"]));
        assert!(accepted_from(&store, &other).unwrap().is_empty());
    }

    #[test]
    fn a_store_that_is_not_right_is_an_error() {
        let dir = tempfile::TempDir::new().unwrap();
        let store = dir.path().join("trust.json");
        fs::write(&store, "[]").unwrap();
        assert!(accepted_from(&store, &store).is_err());
        assert!(accept(&store, &store, &["pears"]).is_err());
        assert_eq!(fs::read_to_string(&store).unwrap(), "[]");
    }
}
