//! What scripts must be allowed for the functions that `neoc` gives them. The crates and the bindgen do not know it, so
//! it is written here by hand. Review a new line like `unsafe`: a wrong one lets scripts do more than people allow.

use luau_vm::Permission;

/// The function comes as the names by which a script finds it. One that is not here needs `--allow=all`.
pub fn needed_for(function: &[&str]) -> Option<&'static [Permission]> {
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
        [
            "@rust/lute",
            "fs",
            "watch",
            "next_change" | "start" | "stop",
        ] => Some(&[Permission::Read]),
        ["@rust/lute", "net", "server", "read_encryption"] => Some(&[Permission::Read]),
        [
            "@rust/lute",
            "net",
            "client",
            "connect" | "next_event" | "request",
        ]
        | [
            "@rust/lute",
            "net",
            "server",
            "close" | "next_event" | "respond" | "serve" | "upgrade",
        ]
        | ["@rust/lute", "net", "socket", "close" | "send"] => Some(&[Permission::Network]),
        // Unlike `require`, it takes the path of any file, and tells whether that is there.
        ["@neoc/luau", "type_of_module"] => Some(&[Permission::Read]),
        // Compiling only calculates, and what is loaded gets no more than the script that loads it. As with `require`,
        // finding a module tells whether it is there.
        [
            "@neoc/luau",
            "compile" | "create_span" | "load" | "parse" | "parse_expression" | "resolve_module",
        ]
        | [
            "@neoc/task",
            "defer" | "deferSelf" | "delay" | "resume" | "spawn" | "wait",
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
        ["@rust/lute", "environment", "all" | "get" | "set"] => Some(&[Permission::Environment]),
        ["@rust/lute", "process", "run" | "run_in_shell"] => Some(&[Permission::Programs]),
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
