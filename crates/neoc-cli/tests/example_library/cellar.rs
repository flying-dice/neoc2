//! A native module for the disk, which the examples of `neoc-module` leave alone: files, folders and the current directory.
//!
//! `mod.rs` beside this file makes a package of it. Scripts call its functions as they are.

use std::{
    env,
    fs::{self, File},
    io::{self, Write},
    path::Path,
};

use neoc_module::{Coded, Methods, Module, Object, ScriptObject};

/// A file that stays open until the script closes it, or its VM ends.
struct Barrel(File);

impl ScriptObject for Barrel {
    const NAME: &'static str = "Barrel";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods.add("write", Self::write).add("close", close)
    }
}

impl Barrel {
    fn write(&mut self, text: &str) -> Result<(), Coded> {
        coded(self.0.write_all(text.as_bytes()))
    }
}

fn close(_barrel: Object<Barrel>) {}

fn coded<T>(result: io::Result<T>) -> Result<T, Coded> {
    result.map_err(|error| Coded::new(&error, "io"))
}

/// Makes the file, or empties it. Waits for a reader if it is a named pipe.
fn open(file: &str) -> Result<Object<Barrel>, Coded> {
    Ok(Object::new(Barrel(coded(File::create(file))?)))
}

/// Waits for the end if it is a named pipe.
fn read(file: &str) -> Result<String, Coded> {
    coded(fs::read_to_string(file))
}

fn write(file: &str, text: &str) -> Result<(), Coded> {
    coded(fs::write(file, text))
}

fn has(file: &str) -> bool {
    Path::new(file).exists()
}

fn remove(file: &str) -> Result<(), Coded> {
    coded(fs::remove_file(file))
}

fn remove_folder(folder: &str) -> Result<(), Coded> {
    coded(fs::remove_dir(folder))
}

/// Makes it the current directory of the program.
fn enter(folder: &str) -> Result<(), Coded> {
    coded(env::set_current_dir(folder))
}

neoc_module::export!(|| Module::new()
    .function("open", open)
    .function("read", read)
    .function("write", write)
    .function("has", has)
    .function("remove", remove)
    .function("remove_folder", remove_folder)
    .function("enter", enter));
