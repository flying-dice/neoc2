//! How a line for the user names things from a package, which can have any number of them with names of any length.

use std::borrow::Cow;

/// Nobody reads more in one line.
const MOST_SHOWN: usize = 20;

/// In bytes, for one name.
pub use neoc_packages::allow_list::LONGEST_NAME;

/// At most [`LONGEST_NAME`] bytes of it.
pub fn start_of(name: &str) -> &str {
    &name[..name.floor_char_boundary(LONGEST_NAME)]
}

/// A long path as `…/` and the last of its components, as many as fit into [`LONGEST_NAME`] bytes. The last one is always
/// whole, which stays bounded because a file system limits it to about 255 characters.
pub fn end_of_path(path: &str) -> Cow<'_, str> {
    if path.len() <= LONGEST_NAME {
        return path.into();
    }
    let mut slashes = path.match_indices('/').map(|(at, _)| at);
    let fits = slashes.find(|at| path.len() - at - 1 <= LONGEST_NAME);
    match fits.or_else(|| path.rfind('/')) {
        Some(at) => format!("…/{}", &path[at + 1..]).into(),
        None => path.into(),
    }
}

/// The first of them, and how many more there are.
pub fn list_of(names: &[String]) -> String {
    let shown = &names[..names.len().min(MOST_SHOWN)];
    let more = match names.len() - shown.len() {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    format!("{}{more}", shown.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_path_is_shown_as_it_is() {
        assert_eq!(end_of_path("src/init.luau"), "src/init.luau");
    }

    #[test]
    fn links_in_one_long_folder_stay_different() {
        let folder = "folder/".repeat(30);
        let first = format!("{folder}first");
        let second = format!("{folder}second");
        let (first, second) = (end_of_path(&first), end_of_path(&second));
        assert_ne!(first, second);
        for (shown, name) in [(first, "first"), (second, "second")] {
            assert!(shown.starts_with("…/folder/"), "{shown}");
            assert!(shown.ends_with(name), "{shown}");
            assert!(shown.len() <= "…/".len() + LONGEST_NAME, "{shown}");
        }
    }

    #[test]
    fn a_long_last_component_is_whole() {
        let name = "a".repeat(LONGEST_NAME + 1);
        assert_eq!(end_of_path(&format!("src/{name}")), format!("…/{name}"));
        assert_eq!(end_of_path(&name), name);
    }

    #[test]
    fn the_longest_that_is_not_cut() {
        let path = format!("a/{}", "b".repeat(LONGEST_NAME - 2));
        assert_eq!(end_of_path(&path), path);
    }

    #[test]
    fn components_fill_all_the_bytes() {
        let end = format!("a/{}", "b".repeat(LONGEST_NAME - 2));
        assert_eq!(end_of_path(&format!("src/{end}")), format!("…/{end}"));
    }

    #[test]
    fn letters_of_several_bytes_are_not_split() {
        // 61 bytes each.
        let folder = format!("a{}", "é".repeat(30));
        let name = format!("b{}", "é".repeat(30));
        let path = format!("{folder}/{name}");
        assert_eq!(end_of_path(&path), format!("…/{name}"));
        let long = "€".repeat(LONGEST_NAME);
        assert_eq!(end_of_path(&long), long);
    }
}
