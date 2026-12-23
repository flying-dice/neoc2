//! Only what `requirements/features` cannot show from outside.

use std::{
    alloc::{Layout, alloc, dealloc, realloc},
    cell::Cell,
    ffi::{CString, c_void},
    fmt, io,
    num::ParseFloatError,
    panic::panic_any,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};

use luau_sys::lua_newstate;

use crate::{
    ErrorCode, Files, Module, Offer, Vm,
    state::{Returned, State},
    typed::Value,
};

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
fn a_function_registered_after_a_hostile_script_works() {
    let hostile: [&[u8]; 2] = [
        b"setfenv(0, {})",
        b"error(setmetatable({}, { __tostring = function() setfenv(0, {}) return 'x' end }))",
    ];
    for source in hostile {
        let mut vm = Vm::new().unwrap();
        let _ = vm.run(c"=test", source);
        vm.register(c"one", |state| state.return_number(1.0))
            .unwrap();
        vm.run(c"=test", b"assert(pcall(one))").unwrap();
    }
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

#[test]
fn a_number_that_the_type_cannot_hold_is_refused() {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"byte", |number: i8| number).unwrap();
    vm.offer(c"count", |number: u32| number).unwrap();
    vm.offer(c"any", |number: f64| number).unwrap();
    let source = br#"
        for _, good in { -128, -1, 0, 127 } do assert(byte(good) == good) end
        for _, bad in { -129, 128, 0.5, 0/0, math.huge } do assert(not pcall(byte, bad)) end
        for _, good in { -0, 1, 4294967295 } do assert(count(good) == good) end
        for _, bad in { -1, 4294967296, 1e300, 0/0, -math.huge } do assert(not pcall(count, bad)) end
        assert(any(math.huge) == math.huge and any(0.5) == 0.5)
        count(-1)
    "#;
    assert_eq!(
        vm.run(c"=test", source).unwrap_err(),
        "test:7: invalid argument #1 to 'count' (whole number from 0 to 4294967295 expected)"
    );
}

#[test]
fn arguments_keep_their_order() {
    let mut vm = Vm::new().unwrap();
    vm.offer(
        c"join",
        |a: &str, b: u8, c: &str, d: f64, e: i32, f: &str, g: u16, h: &str| {
            format!("{a} {b} {c} {d} {e} {f} {g} {h}")
        },
    )
    .unwrap();
    vm.offer(c"nothing", || ()).unwrap();
    let source = br#"
        assert(join("a", 2, "", 4.5, -5, "\u{e9}", 7, "a") == "a 2  4.5 -5 \u{e9} 7 a")
        assert(select('#', nothing()) == 0)
    "#;
    vm.run(c"=test", source).unwrap();
}

#[test]
fn functions_that_others_wrote_need_nothing_added() {
    struct Coded(ParseFloatError);
    impl fmt::Display for Coded {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            self.0.fmt(f)
        }
    }
    impl ErrorCode for Coded {
        fn code(&self) -> &str {
            "parse_float_error"
        }
    }

    let mut vm = Vm::new().unwrap();
    vm.offer(c"sqrt", f64::sqrt).unwrap();
    // Borrows from its argument.
    vm.offer(c"trim", str::trim).unwrap();
    // Their errors can have no code, because the trait is not theirs. So they are wrapped.
    vm.offer(c"parse", |text: &str| text.parse::<f64>().map_err(Coded))
        .unwrap();
    let source = br#"
        assert(sqrt(9) == 3)
        assert(trim("  ab ") == "ab" and trim(" ") == "" and trim(12) == "12")
        assert(parse("0.5") == 0.5)
        local _, err = pcall(parse, "no")
        assert(err.code == "parse_float_error" and err.message == "invalid float literal")
    "#;
    vm.run(c"=test", source).unwrap();
}

#[test]
fn a_result_can_hold_what_it_borrows() {
    fn first_word(text: &str) -> Result<&str, Refusal> {
        text.split_whitespace().next().ok_or(Refusal)
    }

    let mut vm = Vm::new().unwrap();
    vm.offer(c"first_word", first_word).unwrap();
    let source = br#"
        assert(first_word(" ab cd") == "ab")
        assert(select(2, pcall(first_word, "")).code == "refused")
    "#;
    vm.run(c"=test", source).unwrap();
}

#[test]
fn a_function_works_wherever_it_is_called_from() {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"twice", |text: &str| text.repeat(2)).unwrap();
    vm.offer(c"fail", || Err::<(), _>(Refusal)).unwrap();
    vm.offer(c"broken", || -> () { panic!("a bug") }).unwrap();
    let source = br#"
        local function tail(text) return twice(text) end
        assert(tail("ab") == "abab")

        local thread = coroutine.create(function(text)
            text = twice(coroutine.yield(twice(text)))
            assert(select(2, pcall(fail)).code == "refused")
            assert(not pcall(broken))
            return text
        end)
        assert(select(2, coroutine.resume(thread, "ab")) == "abab")
        assert(select(2, coroutine.resume(thread, "cd")) == "cdcd")

        for _, function_ in { fail, broken } do
            assert(not coroutine.resume(coroutine.create(function_)))
        end
        assert(setmetatable({}, { __index = function(_, key) return twice(key) end }).ab == "abab")
    "#;
    vm.run(c"=test", source).unwrap();
}

struct Refusal;

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("no\0pe")
    }
}

impl ErrorCode for Refusal {
    fn code(&self) -> &str {
        "refused"
    }
}

#[test]
fn an_error_has_a_code_a_message_and_a_place() {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"fail", || Err::<(), _>(Refusal)).unwrap();
    let source = br#"
        local _, err = pcall(function() fail() end)
        assert(err.code == "refused" and err.message == "no\0pe")
        assert(tostring(err) == "test:2: no\0pe")
        getmetatable(err).__tostring = nil
        fail()
    "#;
    assert_eq!(vm.run(c"=test", source).unwrap_err(), "test:6: no\0pe");
}

/// Panics when dropped, with another of its kind.
struct PanicsWhenDropped;

impl Drop for PanicsWhenDropped {
    fn drop(&mut self) {
        panic_any(Self)
    }
}

impl fmt::Display for PanicsWhenDropped {
    fn fmt(&self, _: &mut fmt::Formatter) -> fmt::Result {
        Ok(())
    }
}

impl ErrorCode for PanicsWhenDropped {
    fn code(&self) -> &str {
        ""
    }
}

struct PanicsWhenShown;

impl fmt::Display for PanicsWhenShown {
    fn fmt(&self, _: &mut fmt::Formatter) -> fmt::Result {
        panic!("a bug in a message")
    }
}

impl ErrorCode for PanicsWhenShown {
    fn code(&self) -> &str {
        ""
    }
}

#[test]
fn every_panic_becomes_an_error() {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"text", |text: &str| -> () { panic!("{text}") })
        .unwrap();
    vm.offer(c"in_drop", || drop(PanicsWhenDropped)).unwrap();
    vm.offer(c"in_drop_of_error", || Err::<(), _>(PanicsWhenDropped))
        .unwrap();
    vm.offer(c"in_message", || Err::<(), _>(PanicsWhenShown))
        .unwrap();
    vm.offer(c"in_payload", || -> () { panic_any(PanicsWhenDropped) })
        .unwrap();
    vm.offer(c"fine", |number: f64| number).unwrap();
    let source = br#"
        for _, case in {
            { text, "text: it's here" },
            { in_drop, "in_drop: panicked" },
            { in_drop_of_error, "in_drop_of_error: panicked" },
            { in_message, "in_message: a bug in a message" },
            { in_payload, "in_payload: panicked" },
        } do
            local ok, err = pcall(case[1], "it's here")
            assert(not ok and err == case[2], err)
            assert(fine(1) == 1)
        end
    "#;
    vm.run(c"=test", source).unwrap();
}

#[test]
fn an_error_while_returning_drops_the_result() {
    static DROPPED: AtomicBool = AtomicBool::new(false);
    struct CannotBeGiven;
    impl Value for CannotBeGiven {
        type During<'call> = Self;

        fn give(_given: Self, state: State<'_>) -> Returned<'_> {
            state.raise("no")
        }
    }
    impl Drop for CannotBeGiven {
        fn drop(&mut self) {
            DROPPED.store(true, Ordering::Relaxed);
        }
    }

    let mut vm = Vm::new().unwrap();
    vm.offer(c"get", || CannotBeGiven).unwrap();
    vm.run(c"=test", b"assert(not pcall(get))").unwrap();
    assert!(DROPPED.load(Ordering::Relaxed));
}

thread_local! {
    /// How many more times Luau gets memory. After that it is refused once.
    static ALLOCATIONS_LEFT: Cell<Option<u32>> = const { Cell::new(None) };
}

unsafe extern "C-unwind" fn allocate(
    _: *mut c_void,
    memory: *mut c_void,
    old_size: usize,
    new_size: usize,
) -> *mut c_void {
    let layout = |size| Layout::from_size_align(size, 16).unwrap();
    // Luau counts on it that memory can always be made smaller.
    if new_size > old_size {
        let left = ALLOCATIONS_LEFT.get();
        ALLOCATIONS_LEFT.set(left.and_then(|left| left.checked_sub(1)));
        if left == Some(0) {
            return ptr::null_mut();
        }
    }
    // SAFETY: Luau passes null, or what it got from here with the size it asked for.
    unsafe {
        match (memory.is_null(), new_size) {
            (true, 0) => ptr::null_mut(),
            (true, _) => alloc(layout(new_size)).cast(),
            (false, 0) => {
                dealloc(memory.cast(), layout(old_size));
                ptr::null_mut()
            }
            (false, _) => realloc(memory.cast(), layout(old_size), new_size).cast(),
        }
    }
}

struct Missing(u32);

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "there is no {:2000}", self.0)
    }
}

impl ErrorCode for Missing {
    fn code(&self) -> &str {
        "missing"
    }
}

/// Valgrind sees what leaks.
#[test]
fn running_out_of_memory_is_an_error_wherever_it_happens() {
    // SAFETY: the allocator does what Luau asks of one, and nobody else has the new state.
    let mut vm = unsafe { Vm::open(lua_newstate(Some(allocate), ptr::null_mut())) }.unwrap();
    vm.offer(c"refuse_after", |allocations: u32| {
        ALLOCATIONS_LEFT.set(Some(allocations));
    })
    .unwrap();
    vm.offer(c"refuse_no_more", || ALLOCATIONS_LEFT.set(None))
        .unwrap();
    vm.offer(c"get", |n: u32| format!("result {n:2000}"))
        .unwrap();
    vm.offer(c"fail", |n: u32| Err::<(), _>(Missing(n)))
        .unwrap();
    vm.offer(c"broken", |n: u32| -> () { panic!("bug {n:2000}") })
        .unwrap();
    // Luau asks for memory for each long text, but for many small values at once. So this keeps all
    // it makes, until the small ones have had to ask too.
    let source = br#"
        for _, call in { get, fail, broken } do
            local kept, refused = {}, 0
            for n = 1, 1000 do
                refuse_after(n % 4)
                local ok, result = pcall(call, n)
                refuse_no_more()
                -- Luau can do without some of what it asks for.
                if not ok and result == "not enough memory" then
                    refused += 1
                else
                    assert(string.find(tostring(result), `{n}$`))
                end
                kept[n] = result
            end
            assert(refused > 200, refused)
        end
    "#;
    vm.run(c"=test", source).unwrap();
}

/// Files that are only in memory, of which each has its path and content.
struct Memory(&'static [(&'static str, &'static str)]);

impl Files for Memory {
    fn current_directory(&self) -> Option<&str> {
        Some("/home/shop")
    }

    fn is_file(&self, path: &str) -> bool {
        self.0.iter().any(|(file, _)| *file == path)
    }

    fn is_directory(&self, path: &str) -> bool {
        let folder = format!("{path}/");
        self.0.iter().any(|(file, _)| file.starts_with(&folder))
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let file = self.0.iter().find(|(file, _)| *file == path);
        match file.ok_or(io::ErrorKind::NotFound)?.1 {
            "unreadable" => Err(io::ErrorKind::PermissionDenied.into()),
            content => Ok(content.into()),
        }
    }

    fn alias(&self, _: &str, _: &str) -> Option<String> {
        None
    }
}

#[test]
fn require_loads_files_and_rust_and_survives_every_error() {
    const MODULES: &[Module] = &[Module {
        name: c"@rust/shop",
        functions: Vec::new,
        modules: &[Module {
            name: c"numbers",
            functions: || vec![Offer::new(c"double", |number: f64| number * 2.0)],
            modules: &[],
        }],
    }];
    let files = Memory(&[
        // Longer than the buffer that Luau's library tries first.
        (
            "/home/.luaurc",
            r#"{ "aliases": {
                "stock": "/stock",
                "a-longer-name-for-the-same-thing": "/stock",
                "a-much-longer-name-for-the-same-thing": "/stock",
                "a-very-much-longer-name-for-the-same-thing-to-fill-a-buffer": "/stock"
            } }"#,
        ),
        ("/home/shop/failing.luau", "error('no data')"),
        ("/home/shop/invalid.luau", "local = 1"),
        ("/home/shop/unreadable.luau", "unreadable"),
        ("/home/shop/yielding.luau", "coroutine.yield()"),
        (
            "/stock/pears.luau",
            "return require('@rust/shop').numbers.double(4)",
        ),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, MODULES).unwrap();

    let source = b"assert(require('@stock/pears') == 8)
        for _, name in { 'failing', 'invalid', 'missing', 'unreadable', 'yielding' } do
            assert(not pcall(require, './' .. name))
        end
        assert(not pcall(function() require('@rust/shop').numbers.double = nil end))";
    vm.run(c"@main.luau", source).unwrap();
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn only_a_script_from_a_file_can_require() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory(&[("/home/shop/pears.luau", "return 3")]), &[])
        .unwrap();
    vm.run(c"@main.luau", b"require('./pears')").unwrap();
    let error = vm.run(c"=stdin", b"require('./pears')").unwrap_err();
    assert!(error.contains("not supported"), "{error}");
}

#[test]
fn a_vm_gets_require_once() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory(&[]), &[]).unwrap();
    assert!(vm.add_require(Memory(&[]), &[]).is_err());
}

#[test]
fn a_script_on_a_windows_drive_or_share_can_require() {
    let files = Memory(&[
        ("C:/shop/pears.luau", "return 3"),
        ("//server/share/shop/pears.luau", "return 5"),
        (
            "//server/share/shop/fruit/apples.luau",
            "return require('../pears')",
        ),
        (
            "//server/share/shop/.luaurc",
            r#"{ "aliases": { "all": "//server/share" } }"#,
        ),
        ("//server/pears.luau", "return 'outside the share'"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[]).unwrap();
    let drive = br"assert(require('./pears') == 3)";
    vm.run(cr"@C:\shop\main.luau", drive).unwrap();
    let share = b"assert(require('./apples') == 5)
        assert(require('@all/shop/pears') == 5)
        assert(not pcall(require, '../../../pears'))";
    vm.run(cr"@\\server\share\shop\fruit\main.luau", share)
        .unwrap();
}
