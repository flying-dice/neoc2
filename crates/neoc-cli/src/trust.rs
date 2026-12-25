//! Which modules a person has accepted from which `neoc.json`. It is kept with that person's own configuration, because
//! whoever wrote a project could write anything into the project. So nothing in a project may say where this is.

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use crate::{
    files::home_folder,
    whole_file::{change, error_at, read},
};

/// By the path of each `neoc.json`.
type Accepted = BTreeMap<String, BTreeSet<String>>;

/// Where the answers are kept: in `$XDG_CONFIG_HOME` if that is set, else on Windows in `%APPDATA%`, else in `~/.config`.
pub fn store() -> Result<PathBuf, String> {
    let folder = |variable| {
        let folder = env::var_os(variable).map(PathBuf::from);
        // One from the current folder could be in the project.
        folder.filter(|folder| folder.is_absolute())
    };
    let configuration = folder("XDG_CONFIG_HOME")
        .or_else(|| folder("APPDATA").filter(|_| cfg!(windows)))
        .or_else(|| Some(home_folder()?.join(".config")));
    let configuration = configuration.ok_or("there is no home folder to remember an answer in")?;
    Ok(configuration.join("neoc").join("trust.json"))
}

/// The names that were accepted from this file.
pub fn accepted_from(store: &Path, project_file: &Path) -> Result<BTreeSet<String>, String> {
    use io::ErrorKind::{NotADirectory, NotFound};

    // Nothing can be kept for a file without a key, so there is nothing to find either.
    let Ok(key) = key(project_file) else {
        return Ok(BTreeSet::new());
    };
    let text = match check_private(store).and_then(|()| read(store)) {
        Ok(text) => text,
        Err(error) => {
            // An account for a service can have a home folder that is not there, or `/dev/null`.
            if !matches!(error.kind(), NotFound | NotADirectory) {
                let problem = error_at(store, error);
                let _ = writeln!(
                    io::stderr(),
                    "warning: {problem}. No earlier answer counts."
                );
            }
            return Ok(BTreeSet::new());
        }
    };
    let mut accepted = parse(&text).map_err(|problem| error_at(store, problem))?;
    Ok(accepted.remove(&key).unwrap_or_default())
}

pub fn accept(store: &Path, project_file: &Path, names: &[&str]) -> Result<(), String> {
    let key = key(project_file)?;
    if let Some(folder) = store.parent() {
        create_private_folder(folder).map_err(|error| error_at(folder, error))?;
    }
    // Otherwise the answer would not count later.
    match check_private(store) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(error_at(store, error));
        }
        _ => {}
    }
    change(store, 0o600, |text| {
        let mut accepted = parse(text.unwrap_or("{}"))?;
        let names = names.iter().map(|&name| name.to_owned());
        accepted.entry(key).or_default().extend(names);
        let text = serde_json::to_string_pretty(&accepted).map_err(|error| error.to_string())?;
        Ok(text + "\n")
    })
}

/// Whoever else could change the file, or put another one in its place, could answer for the person who runs neoc.
#[cfg(unix)]
fn check_private(store: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;

    const OTHERS_CAN_WRITE: u32 = 0o022;
    let us = rustix::process::geteuid().as_raw();
    // The folder first, because nobody else can change what is in it after that.
    for path in store.parent().into_iter().chain([store]) {
        let found = fs::metadata(path)?;
        if ![0, us].contains(&found.uid()) || found.mode() & OTHERS_CAN_WRITE != 0 {
            let problem = format!("others than you can change {}", path.display());
            return Err(io::Error::other(problem));
        }
    }
    Ok(())
}

/// On Windows, the folder for configuration belongs to one person.
#[cfg(not(unix))]
fn check_private(_: &Path) -> io::Result<()> {
    Ok(())
}

/// With all around it that is missing.
fn create_private_folder(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(folder)
}

fn parse(text: &str) -> Result<Accepted, String> {
    serde_json::from_str(text).map_err(|error| error.to_string())
}

/// The path must be a full one without links, but the file itself can be a link: what one project accepted must not
/// count for another one that has a link to its file. Fails for a path that JSON cannot hold.
fn key(project_file: &Path) -> Result<String, String> {
    let path = project_file.to_str().map(str::to_owned);
    path.ok_or_else(|| error_at(project_file, "its path is not UTF-8"))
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

    #[cfg(unix)]
    #[test]
    fn nobody_else_can_change_what_was_accepted() {
        use std::{fs::Permissions, os::unix::fs::PermissionsExt};

        let dir = tempfile::TempDir::new().unwrap();
        let store = dir.path().join("neoc/trust.json");
        accept(&store, &dir.path().join("neoc.json"), &["pears"]).unwrap();
        let folder = store.parent().unwrap();
        for (path, expected) in [(&*store, 0o600), (folder, 0o700)] {
            let mode = fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, expected);
        }
        let project_file = dir.path().join("neoc.json");
        for (path, private) in [(&*store, 0o600), (folder, 0o700)] {
            let set_mode = |mode| fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
            set_mode(private | 0o020);
            assert!(accepted_from(&store, &project_file).unwrap().is_empty());
            assert!(accept(&store, &project_file, &["pears"]).is_err());
            set_mode(private);
            assert_eq!(accepted_from(&store, &project_file).unwrap().len(), 1);
        }
    }

    #[test]
    fn without_a_place_for_it_nothing_was_accepted() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join("home");
        fs::write(&file, "").unwrap();
        for store in [
            file.join("trust.json"),
            dir.path().join("trust.json"),
            dir.path().into(),
        ] {
            assert!(
                accepted_from(&store, &file).unwrap().is_empty(),
                "{store:?}"
            );
        }
    }

    #[test]
    fn a_store_that_is_not_right_is_an_error() {
        let dir = tempfile::TempDir::new().unwrap();
        let store = dir.path().join("trust.json");
        accept(&store, &store, &["pears"]).unwrap();
        fs::write(&store, "[]").unwrap();
        assert!(accepted_from(&store, &store).is_err());
        assert!(accept(&store, &store, &["pears"]).is_err());
        assert_eq!(fs::read_to_string(&store).unwrap(), "[]");
    }
}
