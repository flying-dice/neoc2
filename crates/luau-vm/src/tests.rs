//! Only what `requirements/features` cannot show from outside.

use std::{
    alloc::{Layout, alloc, dealloc, realloc},
    cell::Cell,
    ffi::{CString, c_int, c_void},
    fmt, io,
    panic::panic_any,
    path::{Path, PathBuf},
    ptr,
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

use luau_sys::{
    LUA_OK, LUA_TFUNCTION, LUA_TSTRING, lua_State, lua_close, lua_cpcall, lua_newstate, lua_settop,
    lua_touserdata, lua_type,
};

use crate::{
    Coded, ErrorCode, Files, Module, Offer, Vm,
    require::configuration,
    state::{Returned, State},
    typed::Value,
    vm::load_source,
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
    let names = ["half", "after"].map(|name| CString::new(name).unwrap());
    vm.register(&names[0], |state| {
        let number = state.number(1);
        state.return_number(number / 2.0)
    })
    .unwrap();
    vm.offer(&names[1], |count: u64| count + 1).unwrap();
    drop(names);

    for (source, expected) in [
        (
            "half('no')",
            "test:1: invalid argument #1 to 'half' (number expected, got string)",
        ),
        (
            "after({})",
            "test:1: invalid argument #1 to 'after' (u64 expected, got table)",
        ),
    ] {
        let error = vm.run(c"=test", source.as_bytes()).unwrap_err();
        assert_eq!(error, expected);
    }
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
    let mut vm = Vm::new().unwrap();
    vm.offer(c"sqrt", f64::sqrt).unwrap();
    // Borrows from its argument.
    vm.offer(c"trim", str::trim).unwrap();
    // Their errors can have no code, because the trait is not theirs. So they are wrapped.
    vm.offer(c"parse", |text: &str| {
        let number = text.parse::<f64>();
        number.map_err(|error| Coded::new(&error, "parse_float_error"))
    })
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

/// A VM with functions that give an integer from a text, so that a test can write every digit.
fn vm_with_integers() -> Vm {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"u64", |digits: &str| digits.parse::<u64>().unwrap())
        .unwrap();
    vm.offer(c"i64", |digits: &str| digits.parse::<i64>().unwrap())
        .unwrap();
    vm.offer(c"unsigned", |number: u64| number).unwrap();
    vm.offer(c"signed", |number: i64| number).unwrap();
    vm.offer(c"size", |number: usize| number).unwrap();
    vm.offer(c"offset", |number: isize| number).unwrap();
    vm
}

#[test]
fn an_integer_keeps_every_digit_at_the_edges() {
    let source = br#"
        for _, digits in { "0", "1", "4294967295", "4294967296", "9007199254740991", "9007199254740992",
            "9007199254740993", "9223372036854775807" } do
            assert(tostring(u64(digits)) == digits and `{unsigned(u64(digits))}` == digits)
            assert(tostring(i64(digits)) == digits and `{signed(i64(digits))}` == digits)
            assert(u64(digits) == u64(digits) and u64(digits) ~= i64(digits))
        end
        for _, digits in { "9223372036854775808", "18446744073709551615" } do
            assert(tostring(unsigned(u64(digits))) == digits)
        end
        for _, digits in { "-1", "-4294967296", "-9007199254740993", "-9223372036854775808" } do
            assert(tostring(signed(i64(digits))) == digits)
        end
        assert(typeof(u64("5")) == "u64" and typeof(i64("5")) == "i64" and type(u64("5")) == "userdata")
    "#;
    vm_with_integers().run(c"=test", source).unwrap();
}

#[test]
fn a_whole_number_in_range_can_be_an_argument() {
    let source = br#"
        local function gives(f, number, digits) assert(tostring(f(number)) == digits, digits) end
        gives(unsigned, -0, "0")
        gives(signed, -0, "0")
        gives(size, -0, "0")
        gives(signed, -1, "-1")
        gives(unsigned, 2^53, "9007199254740992")
        gives(unsigned, 2^53 + 2, "9007199254740994")
        gives(unsigned, 2^64 - 2^11, "18446744073709549568")
        gives(signed, 2^63 - 2^10, "9223372036854774784")
        gives(signed, -2^63, "-9223372036854775808")
        assert(size(2^53) == 2^53 and offset(-2^53) == -2^53 and offset(2^53) == 2^53)
        assert(typeof(size(5)) == "number")

        local neither = { 0.5, 0/0, math.huge, -math.huge, 1e300, 2^127, -2^127, 2^64 }
        for _, bad in neither do
            for _, f in { unsigned, signed, size, offset } do assert(not pcall(f, bad)) end
        end
        for _, case in {
            { unsigned, -1 }, { size, -1 }, { signed, 2^63 }, { signed, -2^63 - 2^11 },
            { size, 2^53 + 2 }, { offset, 2^53 + 2 }, { offset, -2^53 - 2 },
            { unsigned, "5" }, { signed, "5" }, { unsigned }, { unsigned, {} },
            { unsigned, i64("5") }, { signed, u64("5") }, { size, u64("5") },
        } do
            local ok, err = pcall(case[1], case[2])
            assert(not ok and string.find(err, "argument #1 to "), err)
        end
        size(-1)
    "#;
    assert_eq!(
        vm_with_integers().run(c"=test", source).unwrap_err(),
        "test:28: invalid argument #1 to 'size' (whole number from 0 to 9007199254740992 expected)"
    );
}

#[test]
fn a_position_that_a_number_cannot_hold_is_an_error() {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"last", || 1_usize << 53).unwrap();
    vm.offer(c"beyond", || (1_usize << 53) + 1).unwrap();
    vm.offer(c"first", || -1_isize << 53).unwrap();
    vm.offer(c"before", || (-1_isize << 53) - 1).unwrap();
    vm.offer(c"in_result", || Ok::<_, Refusal>(usize::MAX))
        .unwrap();
    let source = br#"
        assert(last() == 2^53 and first() == -2^53)
        for _, f in { beyond, before, in_result } do assert(not pcall(f)) end
        before()
    "#;
    assert_eq!(
        vm.run(c"=test", source).unwrap_err(),
        "test:4: result of 'before' is beyond 2^53: -9007199254740993"
    );
}

#[test]
fn integers_calculate_exactly_or_not_at_all() {
    let source = br#"
        local max, min = u64("18446744073709551615"), i64("-9223372036854775808")
        local top = i64("9223372036854775807")
        local function gives(result, type_, digits)
            assert(typeof(result) == type_ and tostring(result) == digits, `{result}, not {digits}`)
        end
        gives(max - max, "u64", "0")
        gives(max - 2^53, "u64", "18437736874454810623")
        gives(max // u64("10"), "u64", "1844674407370955161")
        gives(max % 10, "u64", "5")
        gives(max / 5, "u64", "3689348814741910323")
        gives(2^64 - max, "u64", "1")
        gives(max * 1, "u64", "18446744073709551615")
        gives(-u64("0"), "u64", "0")
        gives(u64("5") + -5, "u64", "0")
        gives(min + top, "i64", "-1")
        gives(min % -1, "i64", "0")
        gives(-top, "i64", "-9223372036854775807")
        gives(min + 2^63, "i64", "0")
        gives(i64("5") * -0, "i64", "0")
        gives(i64("5") // 1e30, "i64", "0")
        gives(i64("-5") // 1e30, "i64", "-1")

        -- As numbers do.
        for _, a in { -7, -6, 0, 6, 7 } do
            for _, b in { -3, -1, 1, 3 } do
                local integer = signed(a)
                assert((integer // b):tonumber() == a // b and (integer % b):tonumber() == a % b)
                assert((a // signed(b)):tonumber() == a // b and (a % signed(b)):tonumber() == a % b)
                assert((integer < signed(b)) == (a < b) and (integer <= signed(b)) == (a <= b))
                assert((integer > signed(b)) == (a > b) and (integer >= signed(b)) == (a >= b))
            end
        end
        assert(min < top and top <= top and not (top < top) and u64("0") < max)
        local sorted = { max, u64("5"), u64("0") }
        table.sort(sorted)
        assert(sorted[1] == u64("0") and sorted[3] == max)

        local function fails(f, why)
            local ok, err = pcall(f)
            assert(not ok and string.find(err, why, 1, true), err)
        end
        fails(function() return max + 1 end, "out of range for u64")
        fails(function() return max * max end, "out of range for u64")
        fails(function() return max * 2^126 end, "out of range for u64")
        fails(function() return -2^126 - max * 1 end, "out of range for u64")
        fails(function() return u64("0") - 1 end, "cannot calculate 0 - 1: out of range for u64")
        fails(function() return min // -1 end, "out of range for i64")
        fails(function() return min / -1 end, "out of range for i64")
        fails(function() return -min end, "cannot negate -9223372036854775808: out of range for i64")
        fails(function() return top * top end, "out of range for i64")
        for _, zero in { 0, -0, i64("0") } do
            fails(function() return min / zero end, "division by zero")
            fails(function() return min // zero end, "division by zero")
            fails(function() return min % zero end, "division by zero")
        end
        for _, bad in { 0.5, 0/0, math.huge, -math.huge, 1e300, "5", {}, false } do
            fails(function() return max + bad end, "whole number expected")
            fails(function() return bad * max end, "whole number expected")
        end
        fails(function() return max + nil end, "cannot calculate u64 + nil")
        fails(function() return max - min end, "cannot calculate u64 - i64: one type expected")
        fails(function() return max < min end, "cannot compare u64 with i64")
        fails(function() return max <= min end, "cannot compare i64 with u64")
        fails(function() return #max end, "attempt to get length of a u64 value")
        fails(function() return max ^ 2 end, "arithmetic (pow) on u64")
    "#;
    vm_with_integers().run(c"=test", source).unwrap();
}

#[test]
fn an_integer_becomes_a_number_only_whole() {
    let source = br#"
        assert(u64("9007199254740992"):tonumber() == 2^53)
        assert(u64("9007199254740994"):tonumber() == 2^53 + 2)
        assert(i64("-9223372036854775808"):tonumber() == -2^63)
        for _, bad in { u64("9007199254740993"), u64("18446744073709551615"), i64("9223372036854775807") } do
            local ok, err = pcall(function() return bad:tonumber() end)
            assert(not ok and string.find(err, tostring(bad)), err)
        end
    "#;
    vm_with_integers().run(c"=test", source).unwrap();
}

#[test]
fn integers_join_texts() {
    let source = br#"
        local five = u64("5")
        assert("a\0\xff" .. five .. "b" == "a\0\xff5b" and five .. five == "55" and 1 .. five .. 2 == "152")
        for _, bad in { {}, false, print } do
            assert(not pcall(function() return five .. bad end))
            assert(not pcall(function() return bad .. five end))
        end
        local _, err = pcall(function() return five .. nil end)
        assert(string.find(err, "attempt to concatenate u64 with nil"), err)
    "#;
    vm_with_integers().run(c"=test", source).unwrap();
}

#[test]
fn integers_are_table_keys() {
    let source = br#"
        local kept = { [5] = "number", [u64("5")] = "u64", [i64("5")] = "i64" }
        assert(kept[5] == "number" and kept[u64("4") + 1] == "u64" and kept[i64("5")] == "i64")
        kept[u64("5")] = nil
        assert(kept[u64("5")] == nil and kept[i64("5")] == "i64")

        -- Luau places them by their lower 32 bits. If it saw the same ones in all, this took 70 times as long.
        local function time_to_fill(step)
            local start, many = os.clock(), {}
            for i = 1, 20000 do many[step * i] = i end
            for i = 1, 20000 do assert(many[step * i] == i) end
            return os.clock() - start
        end
        assert(time_to_fill(u64("4294967296")) < 10 * time_to_fill(u64("1")))
    "#;
    vm_with_integers().run(c"=test", source).unwrap();
}

#[test]
fn integers_work_in_a_coroutine() {
    let source = br#"
        local thread = coroutine.create(function(count)
            while true do count = coroutine.yield(unsigned(count) + 1) end
        end)
        local count = 0
        for _ = 1, 3 do count = select(2, coroutine.resume(thread, count)) end
        assert(count == u64("3"))
        assert(not coroutine.resume(coroutine.create(function() return count + 0.5 end)))
    "#;
    vm_with_integers().run(c"=test", source).unwrap();
}

#[test]
fn no_script_can_break_the_integers_of_another() {
    let hostile = br#"
        local five = u64("5")
        local shared = getmetatable(five)
        for _, change in {
            function() shared.__add = print end,
            function() shared.new = print end,
            function() shared.__index.tonumber = print end,
            function() rawset(shared, "__add", print) end,
            function() setmetatable(shared, {}) end,
            function() setmetatable(five, {}) end,
            function() table.clear(shared) end,
            function() table.insert(shared, 1) end,
            function() five.x = 1 end,
        } do assert(not pcall(change)) end

        -- What is in there can be called with anything, but makes no integer from nothing.
        local values = { five, i64("-1"), 5, 0/0, "x", false, {}, print, newproxy(true), coroutine.create(print), buffer.create(8) }
        for name, method in shared do
            if type(method) == "function" then
                pcall(setfenv, method, {})
                pcall(method)
                for _, a in values do
                    pcall(method, a)
                    for _, b in values do
                        local ok, result = pcall(method, a, b, a)
                        if ok and type(result) == "userdata" then
                            assert(type(a) == "userdata" or type(b) == "userdata")
                        end
                    end
                end
            end
        end
        assert(not pcall(shared.__add, 1, 2) and not pcall(shared.tonumber, 5))
        assert(typeof(newproxy()) == "userdata" and not pcall(unsigned, newproxy()))
        five = nil
        tostring = nil
        u64 = nil
    "#;
    let mut vm = vm_with_integers();
    vm.run(c"=hostile", hostile).unwrap();
    // Offered after a script has run, and with the types already there.
    vm.offer(c"one", || 1_u64).unwrap();
    let source = br#"
        assert(tostring(u64("5") + one()) == "6" and (u64("5") - 1):tonumber() == 4)
    "#;
    vm.run(c"=test", source).unwrap();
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

#[test]
fn offering_an_integer_can_be_tried_again_when_memory_ran_out() {
    let mut refused = 0;
    // Luau asks for memory for many small values at once, so other ones must have to ask each time.
    for others in 0..256 {
        // SAFETY: the allocator does what Luau asks of one, and nobody else has the new state.
        let mut vm = unsafe { Vm::open(lua_newstate(Some(allocate), ptr::null_mut())) }.unwrap();
        for other in 0..others {
            let name = CString::new(format!("other{other}")).unwrap();
            vm.offer(&name, || ()).unwrap();
        }
        ALLOCATIONS_LEFT.set(Some(0));
        let offered = vm.offer(c"one", || 1_u64);
        ALLOCATIONS_LEFT.set(None);
        if offered.is_err() {
            refused += 1;
            vm.offer(c"one", || 1_u64).unwrap();
        }
        let source = b"assert(tostring(one() + 1) == '2' and typeof(one()) == 'u64')";
        vm.run(c"=test", source).unwrap();
    }
    assert!(refused > 10, "{refused}");
}

/// Valgrind sees what leaks.
#[test]
fn running_out_of_memory_is_an_error_wherever_it_happens() {
    // SAFETY: the allocator does what Luau asks of one, and nobody else has the new state.
    let mut vm = unsafe { Vm::open(lua_newstate(Some(allocate), ptr::null_mut())) }
        .and_then(Vm::with_native_code)
        .unwrap();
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
struct Memory(Vec<(PathBuf, String)>);

impl Memory {
    fn new(files: &[(&str, &str)]) -> Self {
        let files = files.iter();
        Self(
            files
                .map(|(path, content)| (path.into(), (*content).to_owned()))
                .collect(),
        )
    }

    fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.0.iter().map(|(path, _)| path)
    }
}

impl Files for Memory {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(Path::new("/home/shop").join(name))
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.strip_prefix("/home/shop").unwrap_or(file).to_owned()
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        self.paths().find(|file| *file == path).cloned()
    }

    fn is_directory(&self, path: &Path) -> bool {
        self.paths()
            .any(|file| file != path && file.starts_with(path))
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let file = self.0.iter().find(|(file, _)| *file == path);
        match file.ok_or(io::ErrorKind::NotFound)?.1.as_str() {
            "unreadable" => Err(io::ErrorKind::PermissionDenied.into()),
            content => Ok(content.into()),
        }
    }

    fn alias(&self, name: &str, _: &Path) -> Option<PathBuf> {
        match name {
            "top" => Some("/".into()),
            "gone" => Some("/gone".into()),
            "cut" => Some("/home/shop/fruit\0/pears".into()),
            "stand" => Some("/stand/".into()),
            _ => None,
        }
    }
}

/// The numbers are a module inside `@rust/shop`.
const SHOP: Module = Module {
    name: c"@rust/shop",
    functions: Vec::new,
    modules: &[Module {
        name: c"numbers",
        functions: || vec![Offer::new(c"double", |number: f64| number * 2.0)],
        modules: &[],
    }],
};

#[test]
fn a_script_loads_a_file_that_loads_a_rust_module() {
    let files = Memory::new(&[
        ("/home/.luaurc", r#"{ "aliases": { "stock": "/stock" } }"#),
        // On the way up it does not matter that `/home/shop` is a folder too.
        ("/home/shop.luau", "return {}"),
        ("/home/shop/apples.luau", "return 3"),
        (
            "/stock/pears.luau",
            "return require('@rust/shop').numbers.double(4)",
        ),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[SHOP]).unwrap();
    let source = b"assert(require('@stock/pears') == 8)";
    vm.run(c"@main.luau", source).unwrap();
    vm.run(c"@main.luau", source).unwrap();
}

/// The root has no name, so `init.luau` in it is a file like any other.
#[test]
fn a_file_in_the_root_can_be_named_init() {
    let files = Memory::new(&[("/init.luau", "return 3")]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[]).unwrap();
    let source = b"assert(require('./init') == 3 and require('@top/init') == 3)";
    vm.run(c"@/main.luau", source).unwrap();
}

/// Luau's library would take `/home/shop/fruit`, and look for other files from there.
#[test]
fn a_file_whose_path_has_a_zero_byte_is_an_error() {
    let files = Memory::new(&[("/home/shop/fruit\0/pears.luau", "return 3")]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[]).unwrap();
    let source = b"assert(not pcall(require, '@cut'))";
    vm.run(c"@main.luau", source).unwrap();
}

/// `/stand/.lua` is a file in the folder, and not the folder with a suffix.
#[test]
fn an_alias_can_end_with_a_separator() {
    let files = Memory::new(&[
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "same": "/stand/" } }"#,
        ),
        ("/stand/init.luau", "return 3"),
        ("/stand/.lua", "return 4"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[]).unwrap();
    let source = b"assert(require('@stand') == 3 and require('@same') == 3)";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_script_can_catch_the_error_of_a_file_and_go_on() {
    let files = Memory::new(&[
        ("/home/shop/failing.luau", "error('no data')"),
        ("/home/shop/invalid.luau", "local = 1"),
        ("/home/shop/pears.luau", "return 3"),
        ("/home/shop/unreadable.luau", "unreadable"),
        ("/home/shop/yielding.luau", "coroutine.yield()"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[]).unwrap();
    let source = b"for name, expected in {
            failing = 'no data', invalid = 'Expected identifier', missing = 'could not resolve',
            unreadable = 'could not read', yielding = 'can not yield',
        } do
            local loaded, problem = pcall(require, './' .. name)
            assert(not loaded and string.find(problem, expected), problem)
        end
        assert(require('./pears') == 3)";
    vm.run(c"@main.luau", source).unwrap();
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_script_cannot_change_a_rust_module() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), &[SHOP]).unwrap();
    let source = b"local shop = require('@rust/shop')
        assert(not pcall(function() shop.numbers = nil end))
        assert(not pcall(function() shop.numbers.double = nil end))";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn only_a_script_from_a_file_can_require() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[("/home/shop/pears.luau", "return 3")]), &[])
        .unwrap();
    vm.run(c"@main.luau", b"require('./pears')").unwrap();
    let error = vm.run(c"=stdin", b"require('./pears')").unwrap_err();
    assert!(error.contains("not supported"), "{error}");
}

#[test]
fn each_script_gets_modules_of_its_own() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[("/home/shop/pears.luau", "return {}")]), &[])
        .unwrap();
    let source = b"local pears = require('./pears')
        assert(pears.count == nil)
        pears.count = 3
        assert(require('./pears').count == 3)";
    vm.run(c"@first.luau", source).unwrap();
    vm.run(c"@second.luau", source).unwrap();
}

/// On a disk, a folder around the script could have a configuration with this alias.
#[test]
fn an_alias_that_no_configuration_has_is_an_error() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), &[]).unwrap();
    let error = vm.run(c"@main.luau", b"require('@fruit')").unwrap_err();
    assert!(error.contains("@fruit is not a valid alias"), "{error}");
}

#[test]
fn a_path_that_is_not_utf_8_is_not_another_one() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(
        Memory::new(&[
            ("/home/shop/\u{fffd}.luau", "return 3"),
            ("/home/shop/\u{10000}.luau", "return 4"),
        ]),
        &[],
    )
    .unwrap();
    let source = br"assert(require('./\u{fffd}') == 3)
        assert(not pcall(require, './\xff'))
        assert(require('./\u{10000}') == 4)
        -- The same letter as its two halves in UTF-16.
        assert(not pcall(require, './\xed\xa0\x80\xed\xb0\x80'))";
    vm.run(c"@main.luau", source).unwrap();
}

/// The same files, but with paths that start at no root.
struct Relative(Memory);

impl Files for Relative {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(name.to_owned())
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.to_owned()
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        self.0.real_path(path)
    }

    fn is_directory(&self, path: &Path) -> bool {
        self.0.is_directory(path)
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        self.0.read(file)
    }

    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
}

#[test]
fn a_file_is_never_taken_for_a_rust_module() {
    const MODULES: &[Module] = &[Module {
        name: c"@rust/shop",
        functions: Vec::new,
        modules: &[],
    }];
    let files = Relative(Memory::new(&[
        ("@rust/shop.luau", "return 'a file'"),
        ("@rust/main.luau", "return require('./shop')"),
        ("pears.luau", "return 3"),
    ]));
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, MODULES).unwrap();
    let source = b"assert(type(require('@rust/shop')) == 'table')
        assert(require('./@rust/main') == 'a file')
        assert(require('./pears') == 3)
        assert(not pcall(require, '../pears'))
        assert(not pcall(require, '@rust/../pears'))";
    vm.run(c"@main.luau", source).unwrap();
}

/// Loads `pears.luau` by an alias in this `.config.luau`.
fn run_with_configuration(configuration: &str) -> Result<(), crate::Error> {
    let files = Memory::new(&[
        ("/home/shop/.config.luau", configuration),
        ("/home/shop/pears.luau", "return 3"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[]).unwrap();
    vm.run(c"@main.luau", b"assert(require('@fruit') == 3)")
}

#[test]
fn a_text_with_a_zero_byte_in_a_configuration_is_an_error() {
    let configuration = r"return { luau = { aliases = { fruit = './pears\0x' } } }";
    let error = run_with_configuration(configuration).unwrap_err();
    assert!(error.contains("zero byte"), "{error}");
}

#[test]
fn a_configuration_can_have_100_tables_inside_each_other() {
    for innermost in ["{}", "{ 5 }"] {
        let run = |tables: usize| {
            run_with_configuration(&format!(
                "local inner = {innermost}
                for _ = 3, {tables} do inner = {{ inner }} end
                return {{ luau = {{ aliases = {{ fruit = './pears' }} }}, inner = inner }}"
            ))
        };
        run(100).unwrap();
        let error = run(101).unwrap_err();
        assert!(
            error.contains("more than 100 tables"),
            "{innermost}: {error}"
        );
    }
}

#[test]
fn a_configuration_runs_as_luau_says_and_never_ends_the_process() {
    run_with_configuration(
        "export type Fruit = string
        local shared = coroutine.wrap(function(): { [string]: Fruit } return { fruit = './pears' } end)()
        return { luau = { aliases = shared }, again = shared } -- the end",
    )
    .unwrap();
    for (configuration, problem) in [
        (
            "local fruit = {} fruit.fruit = fruit return fruit",
            "more than 100 tables inside each other",
        ),
        ("return {}, {}", "exactly one value"),
        ("\nlocal = 1", ":2: Expected identifier"),
        ("return {} end)()) --", "Expected <eof>"),
        ("\nerror('sold out')", ":2: sold out"),
        ("error({})", "must be a text"),
        ("error()", "must be a text"),
        ("error(5)", "5"),
        (
            "local fruit = {} for _ = 1, 50 do fruit = { fruit, fruit } end return fruit",
            "larger than 10000000 bytes",
        ),
        (
            "return table.create(1000, string.rep('pears', 10_000))",
            "larger than 10000000 bytes",
        ),
        ("coroutine.yield()", "cannot yield"),
        (
            "coroutine.wrap(function() while true do end end)()",
            "timed out",
        ),
    ] {
        let error = run_with_configuration(configuration).unwrap_err();
        assert!(error.contains(problem), "{configuration}: {error}");
    }
}

/// The library makes the VM of a configuration itself, so this cannot refuse it memory from a script.
#[test]
fn a_configuration_without_memory_is_an_error() {
    struct Attempt {
        allocations: u32,
        type_left_to_run: c_int,
    }

    unsafe extern "C-unwind" fn prepare(l: *mut lua_State) -> c_int {
        // SAFETY: called with an attempt by `lua_cpcall`, which is a protected call.
        unsafe {
            let attempt = &mut *lua_touserdata(l, 1).cast::<Attempt>();
            lua_settop(l, 0);
            assert!(load_source(l, c"=config", b"return {}"));
            ALLOCATIONS_LEFT.set(Some(attempt.allocations));
            configuration::prepare(l);
            ALLOCATIONS_LEFT.set(None);
            attempt.type_left_to_run = lua_type(l, -1);
        }
        0
    }

    const ATTEMPTS: u32 = 50;
    let mut refused = 0;
    for allocations in 0..ATTEMPTS {
        let mut attempt = Attempt {
            allocations,
            type_left_to_run: LUA_TSTRING,
        };
        // SAFETY: the allocator does what Luau asks of one, and nobody else has the new state.
        let status = unsafe {
            let l = lua_newstate(Some(allocate), ptr::null_mut());
            assert!(!l.is_null());
            let status = lua_cpcall(l, Some(prepare), (&raw mut attempt).cast());
            // An error skips the line that does this in `prepare`.
            ALLOCATIONS_LEFT.set(None);
            lua_close(l);
            status
        };
        // Running a text instead of a function is an error.
        if status != LUA_OK || attempt.type_left_to_run == LUA_TSTRING {
            refused += 1;
        } else {
            assert_eq!(attempt.type_left_to_run, LUA_TFUNCTION);
        }
    }
    assert!((1..ATTEMPTS).contains(&refused), "{refused}");
}

#[test]
fn an_alias_to_a_whole_file_is_that_file() {
    let files = Memory::new(&[
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": {
                "pears": "/shop/pears.lua",
                "plums": "/shop/plums",
                "settings": "/shop/.config.luau",
                "json": "/shop/.config.json",
                "lua": "/shop/.config.lua"
            } }"#,
        ),
        ("/shop/pears.lua", "return require('./apples')"),
        ("/shop/pears.luau", "return 'another file'"),
        ("/shop/apples.luau", "return 5"),
        ("/shop/plums", "not a script"),
        ("/shop/.config.luau", "return {}"),
        ("/shop/.config.luau.luau", "return 'another file'"),
        ("/shop/.config.lua", "return 11"),
        ("/shop/.config.json", "not a script"),
        ("/shop/.config.json.luau", "return 9"),
        ("/shop/plums.luau", "return 7"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[]).unwrap();
    vm.run(
        c"@main.luau",
        b"assert(require('@pears') == 5)
        assert(require('@plums') == 7)
        assert(not pcall(require, '@settings'))
        assert(require('@json') == 9)
        assert(require('@lua') == 11)",
    )
    .unwrap();
}

#[test]
fn a_vm_gets_require_once() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), &[]).unwrap();
    assert!(vm.add_require(Memory::new(&[]), &[]).is_err());
}

#[test]
fn a_script_in_the_root_of_a_disk_can_require() {
    let mut vm = Vm::new().unwrap();
    let files = Memory::new(&[
        ("/pears.luau", "return 3"),
        ("/.luaurc", r#"{ "aliases": { "fruit": "./pears" } }"#),
    ]);
    vm.add_require(files, &[]).unwrap();
    vm.run(
        c"@/main.luau",
        b"assert(require('./pears') == 3 and require('@fruit') == 3)",
    )
    .unwrap();
}

/// Without its suffix, the first is the folder itself, and the second the one around it.
#[test]
fn a_file_can_have_a_name_of_dots() {
    for script in ["..luau", "...luau"] {
        let path = format!("/home/shop/{script}");
        let aliases = format!(r#"{{ "aliases": {{ "dots": "{path}" }} }}"#);
        let files = Memory::new(&[
            (&path, "return require('./pears')"),
            ("/home/shop/.luaurc", &aliases),
            ("/home/shop/pears.luau", "return 'mine'"),
            ("/home/pears.luau", "return 'of another folder'"),
            ("/pears.luau", "return 'of another folder'"),
        ]);
        let mut vm = Vm::new().unwrap();
        vm.add_require(files, &[]).unwrap();
        let name = CString::new(format!("@{script}")).unwrap();
        let source = b"assert(require('./pears') == 'mine' and require('@dots') == 'mine')";
        vm.run(&name, source).unwrap();
    }
}

/// There is no folder for it to be the module of.
#[test]
fn an_init_file_in_the_root_of_a_disk_can_require() {
    let mut vm = Vm::new().unwrap();
    let files = Memory::new(&[("/pears.luau", "return 3"), ("/init.luau", "return 5")]);
    vm.add_require(files, &[]).unwrap();
    vm.run(
        c"@/init.luau",
        b"assert(require('./pears') == 3)
        assert(not pcall(require, '@top'))",
    )
    .unwrap();
}

#[test]
fn a_relative_alias_can_lead_up_but_not_above_the_root() {
    let files = Memory::new(&[
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "up": "..", "above": "shop/../../../.." } }"#,
        ),
        ("/home/pears.luau", "return 3"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[]).unwrap();
    let source = b"assert(require('@up/pears') == 3)
        assert(not pcall(require, '@above/home/pears'))";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_folder_with_both_kinds_of_configuration_is_an_error() {
    let files = Memory::new(&[
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "fruit": "./pears" } }"#,
        ),
        (
            "/home/shop/.config.luau",
            "return { luau = { aliases = { fruit = './pears' } } }",
        ),
        ("/home/shop/pears.luau", "return 3"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[]).unwrap();
    let error = vm.run(c"@main.luau", b"require('@fruit')").unwrap_err();
    assert!(error.contains("ambiguous configuration file"), "{error}");
}

#[test]
fn an_alias_of_the_host_can_be_the_root_of_a_disk() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[("/shop/pears.luau", "return 3")]), &[])
        .unwrap();
    vm.run(c"@main.luau", b"assert(require('@top/shop/pears') == 3)")
        .unwrap();
}

#[test]
fn an_alias_can_name_one_of_the_host() {
    let files = Memory::new(&[
        ("/home/shop/yellow.luau", "return 7"),
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "home": "@Top/home", "gone": "./yellow" } }"#,
        ),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[]).unwrap();
    // The host has a path for `@gone`, but nothing is there.
    let source = b"assert(require('@home/shop/yellow') == 7)
        assert(require('@gone') == 7)";
    vm.run(c"@main.luau", source).unwrap();
}

fn in_lower_case(path: &Path) -> PathBuf {
    path.as_os_str().to_ascii_lowercase().into()
}

/// A disk where `PEARS` and `pears` are the same name, as on Windows and most Macs.
struct AnyCase(Memory);

impl Files for AnyCase {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        self.0.locate(name)
    }

    fn name(&self, file: &Path) -> PathBuf {
        self.0.name(file)
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        let mut files = self.0.paths();
        files
            .find(|file| in_lower_case(file) == in_lower_case(path))
            .cloned()
    }

    fn is_directory(&self, path: &Path) -> bool {
        let mut folders = self.0.paths().flat_map(|file| file.ancestors().skip(1));
        folders.any(|folder| in_lower_case(folder) == in_lower_case(path))
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.0.read(path)
    }

    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
        self.0.alias(name, from)
    }
}

#[test]
fn the_file_of_a_folder_can_be_in_upper_and_lower_case() {
    let files = [
        (
            "/home/shop/fruit/Init.LUAU",
            "return require('./apples') + require('@self/pears')",
        ),
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "whole": "/home/shop/fruit/INIT.LUAU" } }"#,
        ),
        ("/home/shop/fruit/pears.luau", "return 3"),
        ("/home/shop/fruit/.Config.luau", "return {}"),
        ("/home/shop/apples.luau", "return 5"),
    ];
    let mut vm = Vm::new().unwrap();
    vm.add_require(AnyCase(Memory::new(&files)), &[]).unwrap();
    let source = b"assert(require('./fruit') == 8 and require('./Fruit') == 8)
        assert(require('@whole') == 8)
        for _, name in { 'init', 'INIT', '.config', '.CONFIG' } do
            assert(not pcall(require, './fruit/' .. name))
        end";
    vm.run(c"@main.luau", source).unwrap();

    // Elsewhere this is a name like any other.
    let files = [
        ("/home/shop/INIT.luau", "return require('./init/pears')"),
        ("/home/shop/init/pears.luau", "return 3"),
    ];
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&files), &[]).unwrap();
    vm.run(c"@main.luau", b"assert(require('./INIT') == 3)")
        .unwrap();
}

#[test]
fn a_script_without_a_suffix_is_not_the_file_of_its_folder() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[("/home/shop/pears.luau", "return 3")]), &[])
        .unwrap();
    vm.run(c"@init", b"assert(require('./pears') == 3)")
        .unwrap();
}

/// Each file loads the next one, up to a last one that is nested as deeply as Luau allows.
struct Chain;

impl Chain {
    const FILES: usize = 190;

    fn place(path: &Path) -> Option<usize> {
        let name = path.strip_prefix("/home").ok()?.to_str()?;
        let place = name.strip_suffix(".luau")?.parse().ok();
        place.filter(|place| *place < Self::FILES)
    }
}

impl Files for Chain {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(Path::new("/home").join(name))
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.to_owned()
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        Self::place(path).map(|_| path.to_owned())
    }

    fn is_directory(&self, path: &Path) -> bool {
        path == "/home"
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let next = Self::place(path).unwrap() + 1;
        Ok(if next < Self::FILES {
            format!("return require('./{next}')").into()
        } else {
            "local function f() ".repeat(2000).into()
        })
    }

    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
}

#[test]
fn deep_source_at_the_end_of_many_files_fits_the_stack() {
    let run = || {
        let mut vm = Vm::new().unwrap();
        vm.add_require(Chain, &[]).unwrap();
        vm.run(c"@main.luau", b"require('./0')").unwrap_err()
    };
    let thread = thread::Builder::new().stack_size(Vm::STACK_SIZE);
    let error = thread.spawn(run).unwrap().join().unwrap();
    let last = Chain::FILES - 1;
    assert!(error.contains(&format!("{last}.luau:1:")), "{error}");
}

#[test]
fn a_configuration_is_no_module_but_its_name_can_be_a_folder() {
    let files = Memory::new(&[
        ("/home/shop/.config/pears.luau", "return 3"),
        ("/home/shop/.config.luau", "return {}"),
        ("/home/.config.luau", "return {}"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[]).unwrap();
    let source = b"assert(require('./.config/pears') == 3)
        assert(not pcall(require, '@top/home/.config'))";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_path_with_a_zero_byte_is_an_error() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[("/home/shop/pears.luau", "return 3")]), &[])
        .unwrap();
    let error = vm
        .run(c"@main.luau", br"require('./pears\0x')")
        .unwrap_err();
    assert!(error.contains("zero byte"), "{error}");
}

/// Luau's library calls itself for each of them, so without a limit they fill the stack.
#[test]
fn too_many_aliases_that_name_each_other_are_an_error() {
    let vm_with_aliases = |count: usize| {
        let aliases = (1..count).map(|n| format!(r#""a{}": "@a{n}","#, n - 1));
        let aliases: String = aliases.collect();
        let configuration = format!(
            r#"{{ "aliases": {{ {aliases} "a{}": "/shop" }} }}"#,
            count - 1
        );
        let files = Memory::new(&[
            ("/home/shop/.luaurc", &configuration),
            ("/shop/pears.luau", "return 3"),
        ]);
        let mut vm = Vm::new().unwrap();
        vm.add_require(files, &[]).unwrap();
        vm
    };
    let source = b"assert(require('@a0/pears') == 3)";
    let mut vm = vm_with_aliases(100);
    // Each `require` counts from the start.
    for _ in 0..2 {
        vm.run(c"@main.luau", source).unwrap();
    }
    // The configuration is also longer than the buffer that Luau's library tries first.
    let mut vm = vm_with_aliases(15_000);
    for _ in 0..2 {
        let error = vm.run(c"@main.luau", source).unwrap_err();
        assert!(error.contains("too many aliases"), "{error}");
    }
}

#[test]
fn an_alias_can_be_the_root_of_a_disk_or_a_folder_with_a_suffix() {
    let files = Memory::new(&[
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "root": "/", "folder": "/shop.lua" } }"#,
        ),
        ("/shop/pears.luau", "return 3"),
        ("/shop.lua/pears.luau", "return 5"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[]).unwrap();
    let source = b"assert(require('@root/shop/pears') == 3)
        assert(require('@folder/pears') == 5)";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_module_brings_the_types_of_its_integers() {
    const MODULES: &[Module] = &[Module {
        name: c"@rust/numbers",
        functions: || vec![Offer::new(c"largest", || u64::MAX)],
        modules: &[],
    }];
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), MODULES).unwrap();
    let source = b"local largest = require('@rust/numbers').largest()
        assert(typeof(largest) == 'u64' and largest - 1 < largest)";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_code_is_the_name_of_the_kind() {
    #[derive(Debug)]
    enum Kind {
        BadPear,
        _Unnamed,
        E2BIG,
        WithNumber(#[expect(dead_code)] u32),
        WithField {
            #[expect(dead_code)]
            field: u32,
        },
    }

    let kinds: [&dyn fmt::Debug; 6] = [
        &Kind::BadPear,
        &Kind::_Unnamed,
        &Kind::E2BIG,
        &"BadPear",
        &Kind::WithNumber(3),
        &Kind::WithField { field: 3 },
    ];
    let codes = kinds.map(|kind| {
        Coded::of_kind(String::new(), kind, "other")
            .code()
            .to_owned()
    });
    let expected = [
        "bad_pear",
        "unnamed",
        "e2big",
        "bad_pear",
        "with_number",
        "with_field",
    ];
    assert_eq!(codes, expected);
}

#[test]
fn what_is_no_name_is_no_code() {
    let kinds: [&dyn fmt::Debug; 9] = [
        &404,
        &"_404",
        &"__",
        &"not today",
        &"",
        &None::<u32>,
        &Some("Pear"),
        &true,
        &["Pear"],
    ];
    for kind in kinds {
        assert_eq!(
            Coded::of_kind(String::new(), kind, "other").code(),
            "other",
            "{kind:?}"
        );
    }
}

#[test]
fn an_error_keeps_its_message() {
    let error = Coded::new(&io::Error::other("no pears"), "error");
    assert_eq!((error.code(), &*error.to_string()), ("error", "no pears"));
}
