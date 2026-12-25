//! The sources that were loaded, so that a question can show the line that it is about.

use std::{
    cell::RefCell,
    collections::{HashMap, hash_map::Entry},
    path::Path,
    rc::Rc,
};

/// How many bytes are kept in all. Of what comes later, a question only shows the place.
const MOST_KEPT: usize = 10_000_000;

/// What was loaded, by the name that errors show, because the files can have changed since.
#[derive(Clone, Default)]
pub struct Sources(Rc<RefCell<Kept>>);

#[derive(Default)]
struct Kept {
    /// `None` if there were two different sources with this name, such as when a link was changed. Nobody can say then
    /// which one is meant.
    by_name: HashMap<String, Option<Vec<u8>>>,
    size: usize,
}

impl Sources {
    pub fn add(&self, name: &Path, source: &[u8]) {
        let mut kept = self.0.borrow_mut();
        let size = kept.size + source.len();
        match kept.by_name.entry(name.to_string_lossy().into_owned()) {
            Entry::Occupied(mut other) => {
                if other.get().as_deref() != Some(source) {
                    other.insert(None);
                }
            }
            Entry::Vacant(place) => {
                // Without its source the name still counts, so that no later one is shown for it.
                let fits = size <= MOST_KEPT;
                place.insert(fits.then(|| source.to_owned()));
                if fits {
                    kept.size = size;
                }
            }
        }
    }

    /// The line at a place such as `main.luau:3`. `None` for a file of the library.
    pub fn line_at(&self, place: &str) -> Option<String> {
        let (name, line) = place.rsplit_once(':')?;
        // A project can have a folder with such a name, but `FilesAndLibrary` names it `./@std`. Luau puts the dots in
        // front of the end of a long name, and another file could have that as its whole name.
        if name.starts_with('@') || name.starts_with("...") {
            return None;
        }
        let index = line.parse::<usize>().ok()?.checked_sub(1)?;
        let kept = self.0.borrow();
        let source = kept.by_name.get(name)?.as_ref()?;
        let line = source.split(|&byte| byte == b'\n').nth(index)?;
        Some(String::from_utf8_lossy(line).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_comes_from_what_was_loaded() {
        let sources = Sources::default();
        let file = Path::new("main.luau");
        for _ in 0..2 {
            sources.add(file, b"print(1)\nprint(2)");
            let line = sources.line_at("main.luau:2");
            assert_eq!(line.as_deref(), Some("print(2)"));
        }
        for nothing in ["", "main.luau:0", "main.luau:3", "main.luau:x", "other:1"] {
            assert_eq!(sources.line_at(nothing), None, "{nothing:?}");
        }
        sources.add(Path::new("...cut.luau"), b"print(1)");
        assert_eq!(sources.line_at("...cut.luau:1"), None);
        sources.add(file, b"print(3)");
        assert_eq!(sources.line_at("main.luau:1"), None);
    }

    #[test]
    fn only_so_much_is_kept() {
        let sources = Sources::default();
        let large = "x".repeat(MOST_KEPT - 1);
        for (name, source) in [("large", &*large), ("other", "ab"), ("small", "a")] {
            sources.add(Path::new(name), source.as_bytes());
        }
        assert!(sources.line_at("large:1").is_some());
        assert_eq!(sources.line_at("other:1"), None);
        assert_eq!(sources.line_at("small:1").as_deref(), Some("a"));
    }
}
