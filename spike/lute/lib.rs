use neoc_module::{ErrorCode, Module};

#[derive(Debug)]
struct Failure(String);
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl ErrorCode for Failure {
    fn code(&self) -> &str {
        "io"
    }
}

// v1 workers do not enter the host's executor. Only the module owns this runtime.
fn exists(path: &[u8]) -> Result<bool, Failure> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|e| Failure(e.to_string()))?;
    rt.block_on(lute::fs::exists(path))
        .map_err(|e| Failure(e.to_string()))
}
neoc_module::export!(|| Module::new().function_on_thread("exists", exists));
