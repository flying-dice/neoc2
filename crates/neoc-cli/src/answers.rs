//! The answers `always`. Each is a small file, whose name is a hash of all that the answer is for. They are kept with the
//! configuration of whoever runs neoc, because whoever wrote a project could write anything into the project.

use std::{
    collections::BTreeSet,
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process,
};

use neoc_disk::home_folder;
use sha2::{Digest, Sha256};

use crate::{private_folder::check_only_ours, project::Scope, question::visible, warn};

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
        Self::in_store(&store()?, scope)
    }

    /// The same with the folder for the answers of all scopes.
    fn in_store(store: &Path, scope: &Scope) -> Option<Self> {
        let (scope, folder) = folder_of(store, scope);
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

    /// Keeps all of them, or none, so that what neoc says about them is true also if the disk is full.
    pub fn keep(&self, answers: &[ToKeep]) -> io::Result<()> {
        let mut folders = fs::DirBuilder::new();
        folders.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folders, 0o700);
        folders.create(&self.folder)?;
        check_only_ours(&self.folder)?;
        let files: Vec<_> = answers
            .iter()
            .map(|answer| {
                let name = self.name(answer.module, answer.source.as_deref());
                // A name with a dot is no answer. The process makes it its own.
                let temporary = self.folder.join(format!("{name}.{}", process::id()));
                (temporary, self.folder.join(name), &answer.line)
            })
            .collect();
        // All are written before the first one counts.
        let mut published = 0;
        let result = files
            .iter()
            .try_for_each(|(temporary, _, line)| write_new(temporary, line))
            .and_then(|()| {
                files.iter().try_for_each(|(temporary, file, _)| {
                    fs::rename(temporary, file)?;
                    published += 1;
                    Ok(())
                })
            });
        if result.is_err() {
            for (index, (temporary, file, _)) in files.iter().enumerate() {
                // Nothing can be done if this fails too.
                let _ = fs::remove_file(if index < published { file } else { temporary });
            }
        }
        result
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

/// One answer `always`.
pub struct ToKeep<'a> {
    pub module: &'a str,
    /// For a native module.
    pub source: Option<Vec<u8>>,
    /// For people who look into the file. neoc never reads it.
    pub line: String,
}

/// With the line in it, which is on the disk once this returns.
fn write_new(path: &Path, line: &str) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    writeln!(file, "{line}")?;
    file.sync_all()
}

/// Removes all that was kept for this scope. `false` if there was nothing.
pub fn forget(scope: &Scope) -> Result<bool, String> {
    let store = store().ok_or("there is no home folder with answers")?;
    forget_in(&store, scope)
}

fn forget_in(store: &Path, scope: &Scope) -> Result<bool, String> {
    use io::ErrorKind::{NotADirectory, NotFound};

    let (_, folder) = folder_of(store, scope);
    // Of a link, this removes only the link.
    match fs::remove_dir_all(&folder) {
        Ok(()) => Ok(true),
        Err(error) if matches!(error.kind(), NotFound | NotADirectory) => Ok(false),
        Err(error) => Err(format!("{}: {error}", folder.display())),
    }
}

/// The folder with those of all scopes. `None` if nothing says where the configuration is.
fn store() -> Option<PathBuf> {
    Some(configuration_folder()?.join("neoc/permissions"))
}

/// The hash of the scope, and the folder for its answers.
fn folder_of(store: &Path, scope: &Scope) -> (String, PathBuf) {
    let [kind, path, real_path] = scope.identity();
    let scope = hash(&[b"scope", kind, path, real_path]);
    let folder = store.join(&scope);
    (scope, folder)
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
    use neoc_disk::StartDirectory;
    use tempfile::TempDir;

    use super::*;
    use crate::project::scope_of;

    /// A script and a folder for the answers, both in a new folder.
    fn script_and_store() -> (TempDir, Scope, PathBuf) {
        let dir = TempDir::new().unwrap();
        let script = dir.path().join("main.luau");
        fs::write(&script, "").unwrap();
        let scope = scope_of(&StartDirectory::of_process(), Some(&script)).unwrap();
        let store = dir.path().join("configuration/neoc/permissions");
        (dir, scope, store)
    }

    fn keep_pears(answers: &Answers) -> io::Result<()> {
        answers.keep(&[ToKeep {
            module: "pears",
            source: None,
            line: "pears".to_owned(),
        }])
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn what_is_kept_counts_later_until_it_is_forgotten() {
        let (_dir, scope, store) = script_and_store();
        let answers = Answers::in_store(&store, &scope).unwrap();
        keep_pears(&answers).unwrap();
        // Only what was there at the start counts.
        assert!(!answers.has("pears", None));
        let later = Answers::in_store(&store, &scope).unwrap();
        assert!(later.has("pears", None) && !later.has("plums", None));
        assert_eq!(forget_in(&store, &scope), Ok(true));
        assert_eq!(forget_in(&store, &scope), Ok(false));
        let after = Answers::in_store(&store, &scope).unwrap();
        assert!(!after.has("pears", None));
    }

    #[cfg(windows)]
    fn run(program: &str, arguments: &[&std::ffi::OsStr]) {
        let output = process::Command::new(program).args(arguments).output();
        let output = output.unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    /// Whether an answer in the folder still counts and another one can be kept after `icacls` has granted this.
    #[cfg(windows)]
    fn counts_with(grant: &str) -> bool {
        let (_dir, scope, store) = script_and_store();
        let answers = Answers::in_store(&store, &scope).unwrap();
        keep_pears(&answers).unwrap();
        let folder = folder_of(&store, &scope).1;
        run(
            "icacls",
            &[folder.as_os_str(), "/grant".as_ref(), grant.as_ref()],
        );
        let later = Answers::in_store(&store, &scope);
        let counts = later.is_some_and(|later| later.has("pears", None));
        assert_eq!(keep_pears(&answers).is_ok(), counts, "{grant}");
        counts
    }

    /// By their SIDs, because the names depend on the language of the system: Everyone, and Users.
    #[cfg(windows)]
    #[test]
    fn answers_that_others_can_change_do_not_count() {
        for who in ["*S-1-1-0", "*S-1-5-32-545"] {
            for rights in ["(OI)(CI)W", "(AD)"] {
                assert!(!counts_with(&format!("{who}:{rights}")), "{who} {rights}");
            }
            assert!(counts_with(&format!("{who}:(OI)(CI)R")), "{who}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_in_the_place_of_the_folder_does_not_count() {
        let (dir, scope, store) = script_and_store();
        let answers = Answers::in_store(&store, &scope).unwrap();
        keep_pears(&answers).unwrap();
        let folder = folder_of(&store, &scope).1;
        let moved = dir.path().join("moved");
        fs::rename(&folder, &moved).unwrap();
        let [link, target] = [&folder, &moved].map(|path| path.as_os_str());
        // `cmd` takes a `/` for the start of a flag, and the store was joined with one.
        let link = link.to_string_lossy().replace('/', r"\");
        run(
            "cmd",
            &[
                "/c".as_ref(),
                "mklink".as_ref(),
                "/J".as_ref(),
                link.as_ref(),
                target,
            ],
        );
        assert!(Answers::in_store(&store, &scope).is_none());
        assert!(keep_pears(&answers).is_err());
        // Only the junction goes.
        assert_eq!(forget_in(&store, &scope), Ok(true));
        assert_eq!(fs::read_dir(&moved).unwrap().count(), 1);
    }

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
