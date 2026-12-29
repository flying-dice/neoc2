//! Negative probes of v1. Revisit the boundary when one of these starts compiling.
//!
//! An opaque object with a destructor.
//! ```compile_fail,E0277
//! fn make() -> Box<String> { Box::new(String::new()) }
//! neoc_module::Module::new().function("make", make);
//! ```
//!
//! A future, even if it resolves to a supported value.
//! ```compile_fail,E0277
//! async fn ready() -> bool { true }
//! neoc_module::Module::new().function("ready", ready);
//! ```
//!
//! A script callback passed to Rust.
//! ```compile_fail,E0277
//! fn invoke(callback: fn()) { callback() }
//! neoc_module::Module::new().function("invoke", invoke);
//! ```
//!
//! Access to the calling VM.
//! ```compile_fail,E0277
//! fn host(_vm: &luau_vm::Vm) {}
//! neoc_module::Module::new().function("host", host);
//! ```
