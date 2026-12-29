//! The answers `always`. Each is a small file, whose name is a hash of all that the answer is for. They are kept with the
//! configuration of whoever runs neoc, because whoever wrote a project could write anything into the project.

use std::{
    collections::BTreeSet,
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

use crate::{files::home_folder, project::Scope, question::visible, warn};

/// The answers for one scope.
pub struct Answers {
    scope: String,
    /// With a file for each answer.
    folder: PathBuf,
    /// The names of the files that were there at the start. A script can change what the environment and the current folder
    /// say later, so nothing is looked up again.
    kept: BTreeSet<OsString>,
}

impl Answers {
    /// `None` if nothing counts and nothing can be kept.
    pub fn of(scope: &Scope) -> Option<Self> {
        let (scope, folder) = folder_of(scope)?;
        let kept = match names_in(&folder) {
            Ok(names) => names,
            Err(error) => {
                use io::ErrorKind::{NotADirectory, NotFound};

                // An account for a service can have a home folder that is not there, or `/dev/null`.
                if !matches!(error.kind(), NotFound | NotADirectory) {
                    let folder = visible(&folder.to_string_lossy());
                    warn(format_args!("{folder}: {error}. No earlier answer counts."));
                    return None;
                }
                BTreeSet::new()
            }
        };
        Some(Self {
            scope,
            folder,
            kept,
        })
    }

    /// `source` is for a native module.
    pub fn has(&self, module: &str, source: Option<&[u8]>) -> bool {
        !self.kept.is_empty()
            && self
                .kept
                .contains(&*OsString::from(self.name(module, source)))
    }

    /// `line` is for people who look into the file. neoc never reads it.
    pub fn keep(&self, module: &str, source: Option<&[u8]>, line: &str) -> io::Result<()> {
        let mut folders = fs::DirBuilder::new();
        folders.recursive(true);
        let mut file = fs::OpenOptions::new();
        file.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

            folders.mode(0o700);
            file.mode(0o600);
        }
        folders.create(&self.folder)?;
        check_only_ours(&self.folder)?;
        match file.open(self.folder.join(self.name(module, source))) {
            Ok(mut file) => writeln!(file, "{line}"),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn name(&self, module: &str, source: Option<&[u8]>) -> String {
        let (kind, source): (&[u8], _) = match source {
            Some(source) => (b"native", source),
            None => (b"built in", &[][..]),
        };
        hash(&[
            b"answer",
            self.scope.as_bytes(),
            module.as_bytes(),
            kind,
            source,
        ])
    }
}

/// Removes all that was kept for this scope. `false` if there was nothing.
pub fn forget(scope: &Scope) -> Result<bool, String> {
    use io::ErrorKind::{NotADirectory, NotFound};

    let (_, folder) = folder_of(scope).ok_or("there is no home folder with answers")?;
    // Of a link, this removes only the link.
    match fs::remove_dir_all(&folder) {
        Ok(()) => Ok(true),
        Err(error) if matches!(error.kind(), NotFound | NotADirectory) => Ok(false),
        Err(error) => Err(format!("{}: {error}", folder.display())),
    }
}

/// The hash of the scope, and the folder for its answers. `None` if nothing says where the configuration is.
fn folder_of(scope: &Scope) -> Option<(String, PathBuf)> {
    let [kind, path, real_path] = scope.identity();
    let scope = hash(&[b"scope", kind, path, real_path]);
    let folder = configuration_folder()?.join("neoc/permissions");
    let folder = folder.join(&scope);
    Some((scope, folder))
}

fn configuration_folder() -> Option<PathBuf> {
    let variable = if cfg!(windows) {
        "APPDATA"
    } else {
        "XDG_CONFIG_HOME"
    };
    let folder = env::var_os(variable).map(PathBuf::from);
    // A relative one could be in the project.
    folder.filter(|folder| folder.is_absolute()).or_else(|| {
        let rest = if cfg!(windows) {
            "AppData/Roaming"
        } else {
            ".config"
        };
        Some(home_folder()?.join(rest))
    })
}

fn names_in(folder: &Path) -> io::Result<BTreeSet<OsString>> {
    check_only_ours(folder)?;
    let files = fs::read_dir(folder)?;
    files.map(|file| Ok(file?.file_name())).collect()
}

/// Fails if somebody else could have put an answer there. This one check is enough, without one for the folders around it or for
/// the files: only the owner can have made files in such a folder, and the name of each says which scope it is for. So a
/// folder or a file that somebody else has moved here answers nothing that its owner has not answered.
#[cfg(unix)]
fn check_only_ours(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;

    let found = fs::symlink_metadata(folder)?;
    let us = rustix::process::geteuid().as_raw();
    if !found.is_dir() || found.uid() != us || found.mode() & 0o022 != 0 {
        let problem = "it is not a folder of yours that only you can write to";
        return Err(io::Error::other(problem));
    }
    Ok(())
}

/// Limit: neoc does not look at who can write to it. It is in the profile of the user.
#[cfg(not(unix))]
fn check_only_ours(folder: &Path) -> io::Result<()> {
    fs::metadata(folder).map(drop)
}

/// Each part with its length in front, so that no two lists of parts give the same bytes.
fn hash(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_do_not_run_into_each_other() {
        let lists: [&[&[u8]]; 5] = [
            &[b"ab", b"c"],
            &[b"a", b"bc"],
            &[b"abc"],
            &[b"abc", b""],
            &[],
        ];
        let hashes: BTreeSet<_> = lists.into_iter().map(hash).collect();
        assert_eq!(hashes.len(), lists.len());
    }

    #[test]
    fn an_answer_is_for_one_scope_module_and_source() {
        let answers = |scope: &str| Answers {
            scope: scope.to_owned(),
            folder: PathBuf::new(),
            kept: BTreeSet::new(),
        };
        let shop = answers("shop");
        let names = BTreeSet::from([
            shop.name("pears", None),
            shop.name("pears", Some(b"")),
            shop.name("pears", Some(b"one")),
            shop.name("pears", Some(b"other")),
            shop.name("plums", None),
            answers("market").name("pears", None),
        ]);
        assert_eq!(names.len(), 6);
    }
}
