//! What scripts must be allowed for the functions that `neoc` gives them. The crates and the bindgen do not know it, so
//! it is written here by hand. Review a new line like `unsafe`: a wrong one lets scripts do more than people allow.

use luau_vm::Permission::{self, Environment, Read, Write};

/// The function comes as the names by which a script finds it. One that is not here needs `--allow=all`.
pub fn needed_for(function: &[&str]) -> Option<&'static [Permission]> {
    if let ["@rust/std", in_std @ ..] = function {
        return needed_in_std(in_std);
    }
    match function {
        // They only tell about the program, and end it.
        ["@neoc/program", "argument" | "argument_count" | "exit"] => Some(&[]),
        // They only wait, and run functions that the script has.
        [
            "@neoc/task",
            "spawn" | "defer" | "resume" | "deferSelf" | "delay" | "wait",
        ] => Some(&[]),
        // A worker is another VM of the program, with the permissions of this one.
        ["@neoc/vm", "create"] => Some(&[]),
        // Only a function that needs one of the permissions below opens a file, and `close` takes no path.
        ["@rust/lute", "fs", "close"] => Some(&[]),
        [
            "@rust/lute",
            "fs",
            "exists" | "file_type" | "list_directory" | "open_to_read" | "read",
        ] => Some(&[Read]),
        [
            "@rust/lute",
            "fs",
            "create_directory" | "link" | "open_to_write" | "remove" | "remove_directory" | "write",
        ] => Some(&[Write]),
        ["@rust/lute", "fs", "open_to_read_and_write"] => Some(&[Read, Write]),
        // On Windows, the kind of link that it makes tells whether the target is a folder.
        ["@rust/lute", "fs", "symlink"] if cfg!(windows) => Some(&[Read, Write]),
        ["@rust/lute", "fs", "symlink"] => Some(&[Write]),
        // They only say where the program runs, and on what.
        [
            "@rust/lute",
            "process",
            "current_directory" | "executable_path" | "home_directory",
        ] => Some(&[]),
        [
            "@rust/lute",
            "system",
            "architecture" | "operating_system" | "temporary_directory" | "thread_count",
        ] => Some(&[]),
        _ => None,
    }
}

/// Whole modules are only here if all that Rust has in them calculates, or waits. What is new in any other module needs
/// a line of its own.
fn needed_in_std(function: &[&str]) -> Option<&'static [Permission]> {
    match function {
        [
            "any" | "arch" | "cmp" | "convert" | "hint" | "mem" | "primitive" | "str" | "string",
            ..,
        ] => Some(&[]),
        ["sync", "atomic", ..] => Some(&[]),
        [
            "thread",
            "panicking" | "park_timeout_ms" | "sleep_ms" | "yield_now",
        ] => Some(&[]),
        // They tell about the program, or end it. A panic is an error for the script, since luau-vm does not build with
        // `panic=abort`.
        ["panic", "panic_any"] | ["process", "exit" | "id"] => Some(&[]),

        ["env", "var"] => Some(&[Environment]),
        // It says whether a folder is there. What a path leads to afterwards still needs its own permission.
        ["env", "set_current_dir"] => Some(&[Read]),

        ["fs", "exists" | "read" | "read_to_string"] => Some(&[Read]),
        ["fs", "copy"] => Some(&[Read, Write]),
        [
            "fs",
            "create_dir" | "create_dir_all" | "hard_link" | "remove_dir" | "remove_dir_all"
            | "remove_file" | "rename" | "soft_link" | "write",
        ]
        | ["os", "unix", "fs", "symlink"]
        | ["os", "windows", "fs", "symlink_dir" | "symlink_file"] => Some(&[Write]),

        // Such as `os.unix.fs.chroot`, which changes what every path means.
        _ => None,
    }
}
