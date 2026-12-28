//! What a script gets if a function of Rust fails while there is no memory for the text of the error. In a program of its own, because of
//! its allocator.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    ptr,
};

use luau_vm::{Anything, Coded, ErrorCode, Object, Vm};

thread_local! {
    /// While this is set, Rust gets no memory at all. Luau still does, since it does not ask Rust for it.
    static IS_FULL: Cell<bool> = const { Cell::new(false) };
}

struct Refusing;

// SAFETY: `System` does all of it, and null says that there is no memory.
unsafe impl GlobalAlloc for Refusing {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if IS_FULL.get() {
            return ptr::null_mut();
        }
        // SAFETY: as above.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(memory, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Refusing = Refusing;

struct Pear;

#[test]
fn an_error_that_there_is_no_memory_for_is_still_one_in_the_script() {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"set_full", |is_full: bool| IS_FULL.set(is_full))
        .unwrap();
    vm.offer(c"parse", |text: &str| {
        let number = text.parse::<f64>();
        number.map_err(|error| Coded::new(&error, "parse_float_error"))
    })
    .unwrap();
    vm.offer(c"open", || {
        Err::<(), _>(Coded::of_kind(String::new(), &"NotFound", "error"))
    })
    .unwrap();
    vm.offer(c"pear", || Object::new(Pear)).unwrap();
    vm.offer(c"look", |_: &Pear| {}).unwrap();
    vm.offer(c"look_and_cut", |_: &Pear, _: &mut Pear| {})
        .unwrap();
    vm.offer(c"eat", |_: Object<Pear>| {}).unwrap();
    vm.offer(c"drop", |_: Anything| {}).unwrap();
    vm.offer(c"byte", |_: u8| {}).unwrap();
    vm.offer(c"most", || usize::MAX).unwrap();
    vm.offer(c"texts", |_: Vec<&str>| {}).unwrap();
    let script = r#"
        local eaten, fresh = pear(), pear()
        eat(eaten)
        for name, call in {
            ["an error of Rust"] = function() parse("no") end,
            ["an error with a kind"] = function() open() end,
            ["a value that is gone"] = function() look(eaten) end,
            ["a value that is gone, for any type"] = function() drop(eaten) end,
            ["a value that is used"] = function() look_and_cut(fresh, fresh) end,
            ["a name to keep"] = function() eat(fresh) end,
            ["a number that is too large"] = function() byte(256) end,
            ["a result that is too large"] = function() most() end,
            ["no text"] = function() texts({ {} }) end,
        } do
            local fits, problem = pcall(function()
                set_full(true)
                call()
            end)
            set_full(false)
            assert(not fits, name)
            assert(string.find(tostring(problem), "not enough memory", 1, true), `{name}: {tostring(problem)}`)
        end
        look(fresh)
    "#;
    vm.run(c"=test", script.as_bytes()).unwrap();
}

/// The code is that of Rust's own error for it.
#[test]
fn an_error_that_there_is_no_memory_for_has_a_code() {
    let error = "no".parse::<f64>().unwrap_err();
    IS_FULL.set(true);
    let error = Coded::new(&error, "parse_float_error");
    IS_FULL.set(false);
    assert_eq!(error.code(), "out_of_memory");
    assert_eq!(error.to_string(), "not enough memory");
}
