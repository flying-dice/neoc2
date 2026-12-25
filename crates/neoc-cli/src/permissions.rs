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
