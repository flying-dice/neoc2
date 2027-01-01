//! Writes the first files of a project, for `neoc init` and `neocloud init`. Never changes or deletes a file that is there.

use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

/// Makes the folder and those around it, unless they are there. Returns its real path.
pub fn make_folder(folder: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(folder)
        .and_then(|()| folder.canonicalize())
        .map_err(|error| format!("{}: {error}", folder.display()))
}

/// Writes these files, each a name and its content, into a folder that is there. If anything has one of the names, also a link that leads
/// nowhere, it writes none of them.
///
/// Limit: a file that another program makes in the meantime stays as it is too, but then those before it are written. They also stay,
/// because someone could have changed them already.
pub fn write(folder: &Path, files: &[(&str, &str)]) -> Result<(), String> {
    let mut taken = Vec::new();
    for (name, _) in files {
        let path = folder.join(name);
        match path.symlink_metadata() {
            Ok(_) => taken.push(*name),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }
    if !taken.is_empty() {
        return Err(format!(
            "{}: already there: {}. Nothing was written. Name another FOLDER, or move this away first",
            folder.display(),
            taken.join(", ")
        ));
    }
    let mut begun = Vec::new();
    for (name, content) in files {
        let path = folder.join(name);
        // Fails if there is something by now, and follows no link.
        let written = File::create_new(&path).and_then(|mut file| {
            begun.push(*name);
            file.write_all(content.as_bytes())
        });
        if let Err(error) = written {
            let mut problem = format!("{}: {error}", path.display());
            if !begun.is_empty() {
                let begun = begun.join(", ");
                problem += &format!(
                    ". These are new, and can be incomplete: {begun}. Move them away before you try again"
                );
            }
            return Err(problem);
        }
    }
    Ok(())
}

/// The path as one argument, for people to copy into a shell. On Windows that is PowerShell, and `cmd` takes only what needs no quotes.
pub fn as_argument(path: &Path) -> String {
    let path = path.to_string_lossy();
    let plain = if cfg!(windows) { r"/._-\:" } else { "/._-" };
    let is_plain = |letter: char| letter.is_alphanumeric() || plain.contains(letter);
    if !path.is_empty() && path.chars().all(is_plain) {
        path.into_owned()
    } else if cfg!(windows) {
        // PowerShell expands nothing in single quotes. The curly ones end the text too, and two of any stand for one.
        let mut quoted = String::from("'");
        for letter in path.chars() {
            quoted.push(letter);
            if matches!(letter, '\'' | '\u{2018}'..='\u{201b}') {
                quoted.push(letter);
            }
        }
        quoted + "'"
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILES: &[(&str, &str)] = &[("a", "new a"), ("b", "new b")];

    fn read(folder: &Path, name: &str) -> String {
        fs::read_to_string(folder.join(name)).unwrap()
    }

    #[test]
    fn a_new_folder_gets_all_files() {
        let parent = tempfile::tempdir().unwrap();
        let folder = parent.path().join("my shop/new");
        let real = make_folder(&folder).unwrap();
        assert_eq!(real, folder.canonicalize().unwrap());
        write(&folder, FILES).unwrap();
        assert_eq!(read(&folder, "a"), "new a");
        assert_eq!(read(&folder, "b"), "new b");
    }

    #[test]
    fn one_file_that_is_there_keeps_all_others_from_being_written() {
        for (name, other) in [("a", "b"), ("b", "a")] {
            let folder = tempfile::tempdir().unwrap();
            let folder = folder.path();
            fs::write(folder.join(name), "mine").unwrap();
            let problem = write(folder, FILES).unwrap_err();
            let expected = format!("already there: {name}. Nothing was written");
            assert!(problem.contains(&expected), "{problem}");
            assert_eq!(read(folder, name), "mine");
            assert!(!folder.join(other).exists());
        }
    }

    #[test]
    fn a_folder_with_the_name_of_a_file_is_in_the_way() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("b")).unwrap();
        assert!(write(folder.path(), FILES).is_err());
        assert!(!folder.path().join("a").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_never_followed() {
        use std::os::unix::fs::symlink;

        let folder = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let target = elsewhere.path().join("target");
        let link = folder.path().join("b");
        symlink(&target, &link).unwrap();
        // It leads nowhere at first.
        assert!(write(folder.path(), FILES).is_err());
        assert!(!target.exists());
        fs::write(&target, "mine").unwrap();
        assert!(write(folder.path(), FILES).is_err());
        assert_eq!(read(elsewhere.path(), "target"), "mine");
        assert!(link.is_symlink());
        assert!(!folder.path().join("a").exists());
    }

    /// The second `a` stands for a file that another program makes after the check.
    #[test]
    fn a_file_that_comes_in_the_meantime_stays_too() {
        let folder = tempfile::tempdir().unwrap();
        let problem = write(folder.path(), &[("a", "first"), ("a", "second")]).unwrap_err();
        let expected = "These are new, and can be incomplete: a.";
        assert!(problem.contains(expected), "{problem}");
        assert_eq!(read(folder.path(), "a"), "first");
    }

    #[test]
    fn a_file_is_no_folder() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a");
        fs::write(&file, "mine").unwrap();
        for path in [file.clone(), file.join("b")] {
            assert!(make_folder(&path).is_err(), "{}", path.display());
        }
        assert_eq!(read(folder.path(), "a"), "mine");
    }

    #[test]
    fn a_path_is_one_argument() {
        assert_eq!(as_argument(Path::new("shop/main.luau")), "shop/main.luau");
        assert_eq!(as_argument(Path::new("my shop")), "'my shop'");
        let quoted = if cfg!(windows) {
            "'$(a)''s'"
        } else {
            r"'$(a)'\''s'"
        };
        assert_eq!(as_argument(Path::new("$(a)'s")), quoted);
        #[cfg(windows)]
        for (path, expected) in [
            (r"C:\shop\main.luau", r"C:\shop\main.luau"),
            (r"$env:A\main.luau", r"'$env:A\main.luau'"),
            ("a\u{2019}s", "'a\u{2019}\u{2019}s'"),
        ] {
            assert_eq!(as_argument(Path::new(path)), expected);
        }
    }
}
