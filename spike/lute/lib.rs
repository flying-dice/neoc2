use neoc_module::{Coded, Module};

// v1 workers do not enter the host's executor. Only the module owns this runtime.
fn exists(path: &[u8]) -> Result<bool, Coded> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|e| Coded::new(&e, "io"))?;
    rt.block_on(lute::fs::exists(path))
        .map_err(|e| Coded::new(&e, "io"))
}
neoc_module::export!(|| Module::new().function_on_thread("exists", exists));
