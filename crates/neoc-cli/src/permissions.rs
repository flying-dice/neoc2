//! What scripts must be allowed for the functions that `neoc` gives them. The crates and the bindgen do not know it, so
//! it is written here by hand. Review a new line like `unsafe`: a wrong one lets scripts do more than people allow.

use luau_vm::Permission;

/// The function comes as the names by which a script finds it. One that is not here needs `--allow=all`.
pub fn needed_for(function: &[&str]) -> Option<&'static [Permission]> {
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
        ] => Some(&[Permission::Read]),
        [
            "@rust/lute",
            "fs",
            "create_directory" | "link" | "open_to_write" | "remove" | "remove_directory" | "write",
        ] => Some(&[Permission::Write]),
        ["@rust/lute", "fs", "open_to_read_and_write"] => {
            Some(&[Permission::Read, Permission::Write])
        }
        // On Windows, the kind of link that it makes tells whether the target is a folder.
        ["@rust/lute", "fs", "symlink"] if cfg!(windows) => {
            Some(&[Permission::Read, Permission::Write])
        }
        ["@rust/lute", "fs", "symlink"] => Some(&[Permission::Write]),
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
