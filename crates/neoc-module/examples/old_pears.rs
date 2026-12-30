//! A native module with only the first interface, as one that was built before there was a second one. `export!` makes both, so this
//! writes out the one function that it needs.

use std::sync::OnceLock;

use neoc_module::{Module, interface};

fn first_word(text: &str) -> &str {
    text.split_whitespace().next().unwrap_or_default()
}

// The name is `interface::ENTRY`.
#[unsafe(no_mangle)]
pub extern "C" fn neoc_module_v1() -> *const interface::Module {
    static MODULE: OnceLock<&'static interface::Module> = OnceLock::new();
    *MODULE.get_or_init(|| {
        let module = Module::new()
            .function("count", || 3)
            .function("first_word", first_word);
        module.into_library()
    })
}
