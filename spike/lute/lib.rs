use std::{io, sync::LazyLock};

use neoc_module::{Coded, Module};
use tokio::runtime::{Builder, Runtime};

// Native workers drive one runtime for the lifetime of the loaded library.
static RUNTIME: LazyLock<io::Result<Runtime>> =
    LazyLock::new(|| Builder::new_current_thread().build());

fn exists(path: &[u8]) -> Result<bool, Coded> {
    let rt = RUNTIME.as_ref().map_err(|e| Coded::new(e, "io"))?;
    rt.block_on(lute::fs::exists(path))
        .map_err(|e| Coded::new(&e, "io"))
}
neoc_module::export!(|| Module::new().function_on_thread("exists", exists));
