//! Only what `requirements/features` cannot show from outside.

use std::{
    ffi::CString,
    sync::atomic::{AtomicBool, Ordering},
};

use crate::Vm;

#[test]
fn an_error_runs_the_destructors_of_the_rust_function() {
    static DROPPED: AtomicBool = AtomicBool::new(false);
    struct Witness;
    impl Drop for Witness {
        fn drop(&mut self) {
            DROPPED.store(true, Ordering::Relaxed);
        }
    }

    let mut vm = Vm::new().unwrap();
    vm.register(c"fail", |state| {
        let _witness = Witness;
        state.raise("no")
    })
    .unwrap();

    vm.run(c"=test", b"assert(not pcall(fail))").unwrap();
    assert!(DROPPED.load(Ordering::Relaxed));
}

#[test]
fn an_error_leaves_the_vm_usable() {
    let mut vm = Vm::new().unwrap();
    let error = vm.run(c"=test", b"error('no')").unwrap_err();
    assert_eq!(error, "test:1: no");

    vm.register(c"one", |state| state.return_number(1.0))
        .unwrap();
    vm.run(c"=test", b"assert(one() == 1)").unwrap();
}

#[test]
fn an_error_that_cannot_be_shown_is_still_an_error() {
    let mut vm = Vm::new().unwrap();
    let source = b"error(setmetatable({}, { __tostring = function() error({}) end }))";
    assert_eq!(
        vm.run(c"=test", source).unwrap_err(),
        "error in error handling"
    );
    assert!(vm.run(c"=test", b"coroutine.yield()").is_err());
    vm.run(c"=test", b"").unwrap();
}

#[test]
fn the_name_of_a_function_may_be_temporary() {
    let mut vm = Vm::new().unwrap();
    let name = CString::new("half").unwrap();
    vm.register(&name, |state| {
        let number = state.number(1);
        state.return_number(number / 2.0)
    })
    .unwrap();
    drop(name);

    let error = vm.run(c"=test", b"half('no')").unwrap_err();
    assert_eq!(
        error,
        "test:1: invalid argument #1 to 'half' (number expected, got string)"
    );
}

#[test]
fn text_is_any_bytes() {
    let mut vm = Vm::new().unwrap();
    vm.register(c"check", |state| {
        assert_eq!(state.text(1), b"a\0b\xff");
        assert_eq!(state.text(2), b"");
        state.raise("c\0d")
    })
    .unwrap();

    let error = vm.run(c"=test", br#"check("a\0b\xff", "")"#).unwrap_err();
    assert_eq!(error, "test:1: c\0d");
}

#[test]
fn a_script_changes_nothing_for_the_next() {
    let mut vm = Vm::new().unwrap();
    vm.register(c"one", |state| state.return_number(1.0))
        .unwrap();
    vm.run(c"=test", b"own = 1; assert(own == 1)").unwrap();
    vm.run(c"=test", b"assert(own == nil)").unwrap();
    vm.run(c"=test", b"math.abs = 1").unwrap_err();
    vm.run(c"=test", b"getmetatable(getfenv()).__index.own = 1")
        .unwrap_err();
}

#[test]
fn a_panicking_thread_gets_an_error() {
    struct RunsAScript;
    impl Drop for RunsAScript {
        fn drop(&mut self) {
            let mut vm = Vm::new().unwrap();
            vm.register(c"fail", |state| state.raise("no")).unwrap();
            vm.run(c"=test", b"pcall(fail)").unwrap_err();
        }
    }

    let panics = || {
        let _runs = RunsAScript;
        panic!("on purpose")
    };
    assert!(std::panic::catch_unwind(panics).is_err());
}

#[test]
fn vms_come_and_go() {
    for _ in 0..100 {
        let mut vm = Vm::new().unwrap();
        vm.register(c"one", |state| state.return_number(1.0))
            .unwrap();
        vm.run(c"=test", b"assert(one() == 1)").unwrap();
    }
}
