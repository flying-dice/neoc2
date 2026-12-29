//! A library whose module cannot be made.

use std::panic;

use neoc_module::Module;

struct PanicsAgain;

impl Drop for PanicsAgain {
    fn drop(&mut self) {
        panic!("again");
    }
}

fn module() -> Module {
    panic::panic_any(PanicsAgain)
}

neoc_module::export!(module);

#[test]
fn a_panic_does_not_leave_the_library() {
    assert!(neoc_module_v1().is_null());
    assert!(neoc_module_v2().is_null());
}
