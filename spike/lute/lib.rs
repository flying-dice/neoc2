use neoc_module::{Coded, Module, NeocFunction, Waiting, block_on};

fn exists(waiting: &Waiting, path: &[u8]) -> Result<bool, Coded> {
    block_on(waiting, lute::fs::exists(path))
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
        .function_that_can_ask("exists", exists)
}
neoc_module::export!(module);
