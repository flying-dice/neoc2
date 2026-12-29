use std::{io, sync::LazyLock};

use neoc_module::{Coded, Module, NeocFunction};
use tokio::runtime::{Builder, Runtime};

// Native workers drive one runtime for the lifetime of the loaded library.
static RUNTIME: LazyLock<io::Result<Runtime>> =
    LazyLock::new(|| Builder::new_current_thread().build());

fn exists(path: &[u8]) -> Result<bool, Coded> {
    let rt = RUNTIME.as_ref().map_err(|e| Coded::new(e, "io"))?;
    rt.block_on(lute::fs::exists(path))
        .map_err(|e| Coded::of_kind(e.to_string(), &e.kind(), "error"))
}
fn module() -> Module {
    let task = Module::new()
        .from_neoc(NeocFunction::Spawn)
        .from_neoc(NeocFunction::Defer)
        .from_neoc(NeocFunction::Delay)
        .from_neoc(NeocFunction::Wait);
    Module::new()
        .module("task", task)
        .function_on_thread("exists", exists)
}
neoc_module::export!(module);
