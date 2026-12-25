//! The sources that were loaded, so that a question can show the line that it is about.

use std::{cell::RefCell, collections::HashMap, env, fs, path::PathBuf, rc::Rc};

/// What was loaded from the disk, by the real path. The files can have changed since.
#[derive(Clone)]
pub struct Sources {
    by_path: Rc<RefCell<HashMap<PathBuf, Vec<u8>>>>,
    /// Where neoc started. A place is from there, also when the script went to another folder.
    folder: PathBuf,
}

impl Sources {
    pub fn new() -> Self {
        Self {
            by_path: Rc::default(),
            folder: env::current_dir().unwrap_or_default(),
        }
    }

    pub fn add(&self, real_path: PathBuf, source: &[u8]) {
        self.by_path
            .borrow_mut()
            .insert(real_path, source.to_owned());
    }

    /// The line at a place such as `main.luau:3`. `None` for a file of the library.
    pub fn line_at(&self, place: &str) -> Option<String> {
        let (name, line) = place.rsplit_once(':')?;
        // A project can have a folder with such a name, but `FilesAndLibrary` names it `./@std`.
        if name.starts_with('@') {
            return None;
        }
        let index = line.parse::<usize>().ok()?.checked_sub(1)?;
        let sources = self.by_path.borrow();
        let source = sources.get(&fs::canonicalize(self.folder.join(name)).ok()?)?;
        let line = source.split(|&byte| byte == b'\n').nth(index)?;
        Some(String::from_utf8_lossy(line).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_comes_from_what_was_loaded() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().canonicalize().unwrap().join("main.luau");
        fs::write(&file, "changed\nchanged").unwrap();
        let sources = Sources::new();
        sources.add(file.clone(), b"print(1)\nprint(2)");
        let line_at = |line| sources.line_at(&format!("{}:{line}", file.display()));
        assert_eq!(line_at("2").as_deref(), Some("print(2)"));
        for nothing in ["", "0", "3", "x"] {
            assert_eq!(line_at(nothing), None, "{nothing:?}");
        }
        assert_eq!(sources.line_at(""), None);
    }
}
