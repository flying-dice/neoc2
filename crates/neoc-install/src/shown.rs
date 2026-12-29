//! How a line for the user names things from a package, which can have any number of them with names of any length.

/// Nobody reads more in one line.
const MOST_SHOWN: usize = 20;

/// In bytes, for one name.
pub const LONGEST_NAME: usize = 100;

/// At most [`LONGEST_NAME`] bytes of it.
pub fn start_of(name: &str) -> &str {
    &name[..name.floor_char_boundary(LONGEST_NAME)]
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
