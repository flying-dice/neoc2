//! Which modules a person has accepted from which `neoc.json`. It is kept with that person's own configuration, because
//! whoever wrote a project could write anything into the project. So nothing in a project may say where this is.

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs, io,
    path::{Path, PathBuf},
};

use crate::{
    files::home_folder,
    warn,
    whole_file::{change, error_at, read},
};

/// By the path of each `neoc.json`.
type Accepted = BTreeMap<String, BTreeSet<String>>;

/// Where the answers are kept: in `$XDG_CONFIG_HOME`, or on Windows in `%APPDATA%`, if that is set, else in `~/.config`.
pub fn store() -> Result<PathBuf, String> {
    // Not `XDG_CONFIG_HOME` on Windows: `private_store` checks nothing there, so it would not notice a folder that others can
    // write to.
    let variable = if cfg!(windows) {
        "APPDATA"
    } else {
        "XDG_CONFIG_HOME"
    };
    let configuration = env::var_os(variable).map(PathBuf::from);
    // One from the current folder could be in the project.
    let configuration = configuration
        .filter(|folder| folder.is_absolute())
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
    let text = match private_store(store).and_then(|store| read(&store)) {
        Ok(text) => text,
        Err(error) => {
            // An account for a service can have a home folder that is not there, or `/dev/null`.
            if !matches!(error.kind(), NotFound | NotADirectory) {
                let problem = error_at(store, error);
                warn(format_args!("{problem}. No earlier answer counts."));
            }
            return Ok(BTreeSet::new());
        }
    };
    let mut accepted = parse(&text).map_err(|problem| error_at(store, problem))?;
    Ok(accepted.remove(&key).unwrap_or_default())
}

pub fn accept(store: &Path, project_file: &Path, names: &[&str]) -> Result<(), String> {
    let (store, key) = prepare_store(store, project_file)?;
    change(&store, 0o600, |text| {
        let mut accepted = parse(text.unwrap_or("{}"))?;
        let names = names.iter().map(|&name| name.to_owned());
        accepted.entry(key).or_default().extend(names);
        let text = serde_json::to_string_pretty(&accepted).map_err(|error| error.to_string())?;
        Ok(text + "\n")
    })
}

/// Makes the folder for the answers if it is not there. Fails if answers in it would not count later, or if there can be none
/// about this file. Gives the path to write to, and the key for it.
pub fn prepare_store(store: &Path, project_file: &Path) -> Result<(PathBuf, String), String> {
    let key = key(project_file)?;
    if let Some(folder) = store.parent() {
        create_private_folder(folder).map_err(|error| error_at(folder, error))?;
    }
    let store = private_store(store).map_err(|error| error_at(store, error))?;
    Ok((store, key))
}

/// Whoever else could change the file, or put another one in its place, could answer for the person who runs neoc. That
/// takes a folder on the way to it, or a link to where somebody else can write. So this gives a path without links, in which
/// nobody else can change anything, also if there is no file yet.
#[cfg(unix)]
fn private_store(store: &Path) -> io::Result<PathBuf> {
    use std::os::unix::fs::MetadataExt;

    const OTHERS_CAN_WRITE: u32 = 0o022;
    /// In such a folder, as in `/tmp`, nobody can replace what belongs to somebody else.
    const STICKY: u32 = 0o1000;

    let us = rustix::process::geteuid().as_raw();
    let check = |path: &Path, can_be_sticky: bool| {
        let found = fs::metadata(path)?;
        let is_shared = found.mode() & OTHERS_CAN_WRITE != 0;
        let is_guarded = can_be_sticky && found.mode() & STICKY != 0;
        if ![0, us].contains(&found.uid()) || is_shared && !is_guarded {
            let problem = format!("others than you can change {}", path.display());
            return Err(io::Error::other(problem));
        }
        Ok(())
    };
    let check_around = |path: &Path| check(path, true);
    let check_private = |path: &Path| check(path, false);
    // From the root on, because what is checked later cannot change once those around it are fine.
    let around: Vec<_> = store.ancestors().skip(1).collect();
    around
        .iter()
        .rev()
        .try_for_each(|path| check_around(path))?;
    let folder = store.parent().unwrap_or(store);
    let real_folder = fs::canonicalize(folder)?;
    let mut real_around = real_folder.ancestors().skip(1);
    real_around.try_for_each(check_around)?;
    // Here others could add the file, if there is none yet.
    check_private(&real_folder)?;
    let real_store = real_folder.join(store.file_name().unwrap_or_default());
    for path in [folder, &real_store] {
        if fs::symlink_metadata(path).is_ok_and(|found| found.is_symlink()) {
            return Err(io::Error::other(format!("{} is a link", path.display())));
        }
    }
    match check_private(&real_store) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(real_store),
    }
}

/// Nothing is checked on Windows yet. `%APPDATA%` is private only as long as nobody changes who can write to it.
#[cfg(not(unix))]
fn private_store(store: &Path) -> io::Result<PathBuf> {
    Ok(store.to_owned())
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
    use tempfile::TempDir;

    use super::*;

    /// Also if the one who runs the tests lets a group change all new files.
    fn private(dir: &TempDir) -> &Path {
        #[cfg(unix)]
        fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        dir.path()
    }

    #[test]
    fn what_was_accepted_counts_for_that_file_only() {
        let dir = TempDir::new().unwrap();
        let store = private(&dir).join("neoc/trust.json");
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

        let dir = TempDir::new().unwrap();
        let store = private(&dir).join("neoc/trust.json");
        accept(&store, &dir.path().join("neoc.json"), &["pears"]).unwrap();
        let folder = store.parent().unwrap();
        for (path, expected) in [(&*store, 0o600), (folder, 0o700)] {
            let mode = fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, expected);
        }
        let project_file = dir.path().join("neoc.json");
        for (path, private) in [(&*store, 0o600), (folder, 0o700), (dir.path(), 0o700)] {
            let set_mode = |mode| fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
            set_mode(private | 0o020);
            assert!(accepted_from(&store, &project_file).unwrap().is_empty());
            assert!(accept(&store, &project_file, &["pears"]).is_err());
            // Only around the folder is it enough that nobody can replace what is there.
            set_mode(private | 0o1020);
            let count = accepted_from(&store, &project_file).unwrap().len();
            assert_eq!(count, usize::from(path == dir.path()), "{path:?}");
            set_mode(private);
            assert_eq!(accepted_from(&store, &project_file).unwrap().len(), 1);
        }
    }

    #[test]
    fn without_a_place_for_it_nothing_was_accepted() {
        let dir = TempDir::new().unwrap();
        let file = private(&dir).join("home");
        fs::write(&file, "").unwrap();
        fs::create_dir_all(dir.path().join("neoc/trust.json")).unwrap();
        for store in ["home/trust.json", "trust.json", "neoc/trust.json"] {
            let store = dir.path().join(store);
            assert!(
                accepted_from(&store, &file).unwrap().is_empty(),
                "{store:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_other_answers_does_not_count() {
        use std::os::unix::fs::symlink;

        let dir = TempDir::new().unwrap();
        let store = private(&dir).join("neoc/trust.json");
        accept(&store, &store, &["pears"]).unwrap();
        assert_eq!(accepted_from(&store, &store).unwrap().len(), 1);
        let ours = dir.path().join("ours");
        fs::create_dir(&ours).unwrap();
        symlink("../neoc", ours.join("neoc")).unwrap();
        for ours in [ours.join("neoc/trust.json"), ours.join("trust.json")] {
            let _ = symlink("../neoc/trust.json", &ours);
            assert!(accepted_from(&ours, &store).unwrap().is_empty());
            assert!(accept(&ours, &store, &["pears"]).is_err());
        }
    }

    #[test]
    fn a_store_that_is_not_right_is_an_error() {
        let dir = TempDir::new().unwrap();
        let store = private(&dir).join("neoc/trust.json");
        accept(&store, &store, &["pears"]).unwrap();
        fs::write(&store, "[]").unwrap();
        assert!(accepted_from(&store, &store).is_err());
        assert!(accept(&store, &store, &["pears"]).is_err());
        assert_eq!(fs::read_to_string(&store).unwrap(), "[]");
    }
}
