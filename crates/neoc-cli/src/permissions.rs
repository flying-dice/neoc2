//! What scripts must be allowed for the functions that `neoc` gives them. The crates and the bindgen do not know it, so
//! it is written here by hand. Review a new line like `unsafe`: a wrong one lets scripts do more than people allow.

use luau_vm::Permission;

/// The function comes as a script finds it. One that is not here needs `--allow=all`.
pub fn needed_for(function: &str) -> Option<&'static [Permission]> {
    match function {
        // They only tell about the program, and end it.
        "@neoc/program.argument" | "@neoc/program.argument_count" | "@neoc/program.exit" => {
            Some(&[])
        }
        // They only say where the program runs, and on what.
        "@rust/lute.process.current_directory"
        | "@rust/lute.process.executable_path"
        | "@rust/lute.process.home_directory"
        | "@rust/lute.system.architecture"
        | "@rust/lute.system.operating_system"
        | "@rust/lute.system.temporary_directory"
        | "@rust/lute.system.thread_count" => Some(&[]),
        _ => None,
    }
}
