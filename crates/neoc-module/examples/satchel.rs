//! The native module that the tests load for the arguments of the script. It has nothing of its own, only what it gets from neoc.

use neoc_module::{Module, NeocFunction};

neoc_module::export!(|| Module::new().from_neoc(NeocFunction::ScriptArguments));
