//! What belongs to the program that runs a script. It is here and not in the crate `lute`, because only `neoc`
//! knows which arguments are for the script, and because `exit` needs `luau_vm` to write the output out first.

use std::{io, process};

use luau_vm::{Coded, Module, Offer, flush_output};

use crate::arguments::Arguments;

pub const MODULE: Module = Module {
    name: c"@neoc/program",
    functions: || {
        vec![
            Offer::new(c"argument", argument).needs(&[]),
            Offer::new(c"argument_count", || Arguments::of_script().len()).needs(&[]),
            Offer::new(c"exit", |status: i32| -> () {
                flush_output();
                process::exit(status)
            })
            .needs(&[]),
        ]
    },
    modules: &[],
};

/// The argument at this place, of which 0 is the script. What is not UTF-8 in it becomes the character `U+FFFD`.
fn argument(place: u32) -> Result<String, Coded> {
    let argument = Arguments::of_script().get(place as usize);
    let argument = argument.ok_or_else(|| {
        let error = io::Error::other(format!("there is no argument {place}"));
        Coded::new(&error, "no_argument")
    })?;
    Ok(argument.to_string_lossy().into_owned())
}
