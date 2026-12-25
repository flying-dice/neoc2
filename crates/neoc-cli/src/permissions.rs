//! What scripts must be allowed for the functions that `neoc` gives them. The crates and the bindgen do not know it, so
//! it is written here by hand. Review a new line like `unsafe`: a wrong one lets scripts do more than people allow.

use luau_vm::Permission::{self, Environment, Programs, Read, Write};

/// The function comes as the names by which a script finds it. One that is not here needs `--allow=all`.
pub fn needed_for(function: &[&str]) -> Option<&'static [Permission]> {
    if let ["@rust/std", in_std @ ..] = function {
        return needed_in_std(in_std);
    }
    match function {
        // They only tell about the program, let out what it has printed, and end it.
        [
            "@neoc/program",
            "argument" | "argument_count" | "exit" | "flush_output",
        ] => Some(&[]),
        // Only a function that needs one of the permissions below opens a file, and `close` takes no path.
        ["@rust/lute", "fs", "close"] => Some(&[]),
        [
            "@rust/lute",
            "fs",
            "exists" | "file_type" | "list_directory" | "metadata" | "open_to_read" | "read",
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
        // Unlike `require`, it takes the path of any file, and tells whether that is there.
        ["@neoc/luau", "type_of_module"] => Some(&[Read]),
        // Compiling only calculates, and what is loaded gets no more than the script that loads it. As with `require`,
        // finding a module tells whether it is there.
        [
            "@neoc/luau",
            "compile" | "create_span" | "load" | "parse" | "parse_expression" | "resolve_module",
        ] => Some(&[]),
        // They only calculate, make random keys, or tell the time.
        [
            "@rust/lute",
            "crypto",
            "digest" | "hash_password" | "is_password" | "new_key" | "open" | "seal",
        ]
        | ["@rust/lute", "time", "divide" | "multiply" | "now"] => Some(&[]),
        // What a script prints, and what people type or send to neoc.
        ["@rust/lute", "io", "read" | "write"] => Some(&[]),
        ["@rust/lute", "environment", "all" | "get" | "set"] => Some(&[Environment]),
        ["@rust/lute", "process", "run" | "run_in_shell"] => Some(&[Programs]),
        // They only say where the program runs, and on what.
        [
            "@rust/lute",
            "process",
            "current_directory" | "executable_path" | "home_directory",
        ] => Some(&[]),
        [
            "@rust/lute",
            "system",
            "architecture"
            | "host_name"
            | "memory"
            | "operating_system"
            | "processors"
            | "temporary_directory"
            | "thread_count"
            | "uptime",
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
