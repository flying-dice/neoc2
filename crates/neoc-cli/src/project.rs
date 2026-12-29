//! What a script belongs to, for the answers that neoc keeps: its project, or else only the script.

use std::path::{Path, PathBuf};

use neoc_packages::allow_list;

use crate::start_directory::StartDirectory;

pub struct Scope {
    /// Whether it is a folder with a `neoc.json`. Else it is a script.
    is_project: bool,
    /// With the links that were used to get there. People are shown this one.
    path: PathBuf,
    /// Without links, so that neoc asks again once a link on the way leads elsewhere.
    real_path: PathBuf,
}

impl Scope {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What `always` holds for, for people. It is for the path, whatever is there.
    pub fn always_for(&self) -> String {
        let place = if self.is_project { "in" } else { "at" };
        format!("whatever is {place} {}", self.path.display())
    }

    /// The file with the list of the project.
    pub fn list_file(&self) -> Option<PathBuf> {
        self.is_project.then(|| self.path.join(allow_list::FILE))
    }

    /// What tells it from all others.
    pub fn identity(&self) -> [&[u8]; 3] {
        let kind: &[u8] = if self.is_project {
            b"project"
        } else {
            b"script"
        };
        let [path, real_path] =
            [&self.path, &self.real_path].map(|path| path.as_os_str().as_encoded_bytes());
        [kind, path, real_path]
    }
}

/// The nearest folder around the script that has a `neoc.json`, or else the script itself. `script` is its absolute path,
/// with links. The error says why nothing can be kept for it.
pub fn scope_of(directory: &StartDirectory, script: Option<&Path>) -> Result<Scope, String> {
    let script = script.ok_or("the system does not say where it is")?;
    // What a pipe or a device gives is not the same the next time, also inside a project. And a folder is no script, whose
    // project would be one further out.
    if !directory.is_file(script) {
        return Err("it is no file, so neoc keeps no answers for it".to_owned());
    }
    let mut project = None;
    for folder in script.ancestors().skip(1) {
        // If neoc cannot tell, a folder further out must not stand in for this one.
        let found = directory.try_is_file(&folder.join(allow_list::FILE));
        if found.map_err(|error| format!("{}: {error}", folder.display()))? {
            project = Some(folder);
            break;
        }
    }
    let path = project.unwrap_or(script);
    let real_path = directory.real_path(path);
    Ok(Scope {
        is_project: project.is_some(),
        path: path.to_owned(),
        real_path: real_path.map_err(|error| format!("{}: {error}", path.display()))?,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn the_nearest_neoc_json_makes_the_project() {
        let dir = TempDir::new().unwrap();
        let dir = dir.path();
        let directory = StartDirectory::of_process();
        fs::create_dir_all(dir.join("shop/tools/neoc.json")).unwrap();
        let script = dir.join("shop/tools/main.luau");
        fs::write(&script, "").unwrap();
        // A folder with that name is no `neoc.json`.
        let scope = scope_of(&directory, Some(&script)).unwrap();
        assert_eq!((scope.is_project, scope.path()), (false, &*script));
        assert_eq!(scope.list_file(), None);
        fs::write(dir.join("neoc.json"), "{}").unwrap();
        let scope = scope_of(&directory, Some(&script)).unwrap();
        assert_eq!((scope.is_project, scope.path()), (true, dir));
        fs::write(dir.join("shop/neoc.json"), "{}").unwrap();
        let scope = scope_of(&directory, Some(&script)).unwrap();
        assert_eq!(scope.path(), dir.join("shop"));
    }

    #[test]
    fn what_is_no_file_has_no_scope() {
        let dir = TempDir::new().unwrap();
        let directory = StartDirectory::of_process();
        for script in [dir.path(), &dir.path().join("gone.luau")] {
            assert!(scope_of(&directory, Some(script)).is_err(), "{script:?}");
        }
        assert!(scope_of(&directory, None).is_err());
        // Not even the one of the project around it.
        fs::write(dir.path().join("neoc.json"), "{}").unwrap();
        let folder = dir.path().join("tools");
        fs::create_dir(&folder).unwrap();
        for script in [dir.path(), &folder, &dir.path().join("gone.luau")] {
            assert!(scope_of(&directory, Some(script)).is_err(), "{script:?}");
        }
    }
}
