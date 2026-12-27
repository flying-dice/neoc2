//! Only what `requirements/features` cannot show from outside.

use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap},
    ffi::{CString, c_int},
    fmt, io,
    marker::PhantomData,
    panic::panic_any,
    ptr,
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
    thread,
    time::Duration,
};

use luau_sys::{
    LUA_GCSTEP, lua_close, lua_createtable, lua_gc, lua_pushboolean, lua_pushstring, lua_rawseti,
    lua_setfield, lua_setmetatable,
};

use crate::{
    Anything, Coded, Copied, Either, ErrorCode, Item, Key, Limits, Object, Vm,
    limits::Limiter,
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
fn an_error_without_a_text_is_still_an_error() {
    let mut vm = Vm::new().unwrap();
    assert_eq!(vm.run(c"=test", b"error({})").unwrap_err(), "");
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
        b"one, pcall = 1, nil",
        b"coroutine.finally(coroutine.running(), function() one, pcall = 1, nil end)",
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

#[test]
fn bytes_and_lists_of_texts_arrive_whole() {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"same", |bytes: &[u8]| bytes.to_vec()).unwrap();
    fn after_first(bytes: &[u8]) -> &[u8] {
        bytes.get(1..).unwrap_or_default()
    }
    vm.offer(c"after_first", after_first).unwrap();
    vm.offer(c"lines", |bytes: &[u8]| -> Vec<Vec<u8>> {
        bytes.split(|&byte| byte == b'\n').map(Vec::from).collect()
    })
    .unwrap();
    vm.offer(c"numbered", |count: u32| -> Vec<String> {
        (1..=count).map(|n| n.to_string()).collect()
    })
    .unwrap();
    let source = br#"
        for _, bytes in { "", "\0", "\xff\xfe", "pears" } do
            assert(same(bytes) == bytes and after_first("x" .. bytes) == bytes)
        end
        local all = lines("a\0\n\n\xff")
        assert(#all == 3 and all[1] == "a\0" and all[2] == "" and all[3] == "\xff")
        assert(next(numbered(0)) == nil)
        local many = numbered(100000)
        assert(#many == 100000 and many[100000] == "100000")
        many[1] = "changed"
        assert(numbered(1)[1] == "1")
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
pub(crate) struct PanicsWhenDropped;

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
    /// How many more times a VM on this thread gets memory. After that it is refused once.
    pub(crate) static ALLOCATIONS_LEFT: Cell<Option<u32>> = const { Cell::new(None) };
}

/// For the allocator of a VM that asks for more.
pub(crate) fn is_allocation_refused() -> bool {
    let left = ALLOCATIONS_LEFT.get();
    ALLOCATIONS_LEFT.set(left.and_then(|left| left.checked_sub(1)));
    left == Some(0)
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
        let mut vm = Vm::without_native_code().unwrap();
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
    let mut vm = Vm::new().unwrap();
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
    vm.offer(c"hold", |n: u32| Object::new(n)).unwrap();
    vm.offer(c"held", |n: &u32| *n).unwrap();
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
        local kept, refused = {}, 0
        for n = 1, 10000 do
            refuse_after(0)
            local ok, result = pcall(hold, n)
            refuse_no_more()
            if ok then assert(held(result) == n) else refused += 1 end
            kept[n] = result
        end
        assert(refused > 10, refused)
    "#;
    vm.run(c"=test", source).unwrap();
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

pub(crate) fn time_limit(time: Duration) -> Limits {
    Limits {
        time: Some(time),
        memory: None,
    }
}

pub(crate) fn memory_limit(memory: usize) -> Limits {
    Limits {
        time: None,
        memory: Some(memory),
    }
}

/// Stops scripts at many places. Valgrind sees what breaks.
#[test]
fn a_script_can_be_stopped_anywhere() {
    let source = br#"
        local text = string.rep("a", 30)
        local function deeper(n)
            local all = {}
            for i = 1, 5 do all[i] = { i } end
            if n > 0 then pcall(deeper, n - 1) end
            table.sort(all, function(a, b) return a[1] > b[1] end)
            string.gsub(text, "a", function() return "b" end)
            for _, item in all do text = string.sub(text .. item[1], -30) end
        end
        while true do
            pcall(deeper, 5)
            local inner = coroutine.wrap(function() deeper(2) coroutine.yield() deeper(2) end)
            inner()
            pcall(inner)
        end
    "#;
    for vm in [Vm::new(), Vm::without_native_code()] {
        let mut vm = vm.unwrap();
        for step in 0..60 {
            let time = Duration::from_micros(step * 37);
            vm.limit(time_limit(time));
            let error = vm.run(c"=test", source).unwrap_err();
            let reason = format!(": the script takes longer than its limit of {time:?}");
            assert!(
                error.starts_with("test:") && error.ends_with(&reason),
                "{error}"
            );
        }
        vm.limit(Limits::default());
        vm.run(c"=test", b"for _ = 1, 1000 do pcall(error) end")
            .unwrap();
    }
}

#[test]
fn a_deadline_never_stops_the_next_script() {
    let runs = || {
        let mut vm = Vm::new().unwrap();
        for step in 0..300 {
            // About as long as the script takes, so that both often end together.
            vm.limit(time_limit(Duration::from_micros(step)));
            let _ = vm.run(c"=test", b"for _ = 1, 10000 do end");
            vm.limit(Limits::default());
            vm.run(c"=test", b"for _ = 1, 1000 do end").unwrap();
        }
    };
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(runs);
        }
    });
}

#[test]
fn a_script_without_time_does_nothing() {
    thread_local! {
        static CALLS: Cell<u32> = const { Cell::new(0) };
    }

    let mut vm = Vm::new().unwrap();
    vm.offer(c"act", || CALLS.set(CALLS.get() + 1)).unwrap();
    vm.limit(time_limit(Duration::ZERO));
    for _ in 0..100 {
        let error = vm.run(c"=test", b"act()").unwrap_err();
        assert!(error.ends_with("its limit of 0ns"), "{error}");
    }
    assert_eq!(CALLS.get(), 0);
}

/// Without this, a host could not rely on the time of what succeeds.
#[test]
fn a_script_that_ends_too_late_has_not_succeeded() {
    let limiter = Limiter::new();
    // SAFETY: the limiter stays here until the state is closed.
    unsafe {
        let main = limiter.new_state();
        assert!(!main.is_null());
        limiter.attach(main);
        limiter.set_limits(time_limit(Duration::from_millis(1)));
        let error = limiter.within(|| {
            thread::sleep(Duration::from_millis(5));
            limiter.end_script();
            Ok(())
        });
        assert_eq!(
            error.unwrap_err(),
            "the script takes longer than its limit of 1ms"
        );
        limiter.detach();
        lua_close(main);
    }
}

#[test]
fn a_script_stops_when_the_rust_function_it_waits_for_returns() {
    thread_local! {
        static HAS_WAITED: Cell<bool> = const { Cell::new(false) };
    }

    let mut vm = Vm::new().unwrap();
    vm.register(c"wait", |state| {
        // SAFETY: a script with a time limit calls this.
        unsafe { state.end_time() };
        HAS_WAITED.set(true);
        state.return_nothing()
    })
    .unwrap();
    vm.limit(time_limit(Duration::from_secs(60)));
    let error = vm.run(c"=test", b"\npcall(wait)\nlocal done").unwrap_err();
    assert!(HAS_WAITED.get());
    let place = error.strip_suffix(": the script takes longer than its limit of 60s");
    assert!(
        place.is_some_and(|place| place.starts_with("test:")),
        "{error}"
    );
}

#[test]
fn any_memory_limit_at_any_time_is_an_error_at_worst() {
    let source = br#"
        local all = {}
        for i = 1, 300 do
            pcall(function() all[i] = string.rep("x", i * 10) end)
            coroutine.wrap(function() all[-i] = { i } end)()
        end
    "#;
    let (mut stopped, mut finished) = (0, 0);
    // From less than the VM has from the start to more than the script needs.
    for limit in (0..3 << 20).step_by(20_000) {
        let mut vm = Vm::new().unwrap();
        vm.limit(memory_limit(limit));
        // The limit is only for scripts.
        vm.offer(c"one", || 1_u64).unwrap();
        match vm.run(c"=test", source) {
            Ok(()) => finished += 1,
            Err(error) => {
                assert!(
                    error.contains("needs more memory than its limit of"),
                    "{error}"
                );
                stopped += 1;
            }
        }
        vm.limit(Limits::default());
        vm.run(c"=test", b"assert(one():tonumber() == 1)").unwrap();
    }
    assert!(stopped > 10 && finished > 10, "{stopped} {finished}");
}

#[test]
fn a_vm_never_holds_more_than_its_limit() {
    thread_local! {
        static MOST_KIB: Cell<f64> = const { Cell::new(0.0) };
    }

    let limit = 16 << 20;
    let mut vm = Vm::new().unwrap();
    vm.offer(c"holds", |kib: f64| MOST_KIB.set(kib.max(MOST_KIB.get())))
        .unwrap();
    // Everything is still in use, up to the end. The last pieces are smaller than a sixteenth.
    for piece in [100, 10_000, 500_000] {
        vm.limit(memory_limit(limit));
        let source = format!(
            "local all = {{}}
            while true do all[#all + 1] = buffer.create({piece}) holds(gcinfo()) end"
        );
        vm.run(c"=test", source.as_bytes()).unwrap_err();
        let most = MOST_KIB.replace(0.0);
        assert!((14_000.0..=16_384.0).contains(&most), "{most} KiB");
    }
    vm.limit(memory_limit(1 << 10));
    let error = vm.run(c"=test", b"local one = 1").unwrap_err();
    assert!(error.ends_with("its limit of 1 KiB"), "{error}");
}

/// Luau moves a weak table to a smaller place in a collection, and asks for that place first.
#[test]
fn a_collection_keeps_to_the_limit_and_stops_nothing() {
    const ENTRIES: usize = 1 << 16;
    const BYTES_PER_ENTRY: usize = 32;
    const TABLE_BYTES: usize = ENTRIES * BYTES_PER_ENTRY;
    const SMALLER_TABLE_BYTES: usize = TABLE_BYTES / 2;

    let limiter = Limiter::new();
    // SAFETY: the limiter stays here until the state is closed. `main` has room for three values.
    unsafe {
        let main = limiter.new_state();
        assert!(!main.is_null());
        limiter.attach(main);
        lua_createtable(main, 0, ENTRIES as c_int);
        lua_createtable(main, 0, 1);
        lua_pushstring(main, c"vs".as_ptr());
        lua_setfield(main, -2, c"__mode".as_ptr());
        lua_setmetatable(main, -2);
        for key in 1..=20_000 {
            lua_pushboolean(main, 1);
            lua_rawseti(main, -2, -key);
        }
        let before = limiter.used();
        assert!(before > TABLE_BYTES);
        // Far from the limit, so nothing is collected yet.
        limiter.set_limits(memory_limit(1 << 30));
        limiter.start_script();
        for room in [SMALLER_TABLE_BYTES / 2, SMALLER_TABLE_BYTES * 2] {
            limiter.set_limits(memory_limit(before + room));
            // Steps as Luau takes them by itself, to the end of the collection that it is in, and
            // then for a whole one.
            for _ in 0..2 {
                while lua_gc(main, LUA_GCSTEP, 1) == 0 {}
            }
            assert!(!limiter.was_stopped());
            let fits = room > SMALLER_TABLE_BYTES;
            assert_eq!(limiter.used() < TABLE_BYTES, fits);
            if !fits {
                limiter.collect(main);
                assert!(!limiter.was_stopped());
                assert!(limiter.used() > TABLE_BYTES);
            }
        }
        limiter.end_script();
        limiter.detach();
        lua_close(main);
    }
}

/// The same in a collection that comes because Rust values hold much memory.
#[test]
fn a_collection_for_rust_values_stops_nothing() {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"make", || Object::new(vec![0_u8; 70 << 20]))
        .unwrap();
    vm.limit(memory_limit(3_800_000));
    vm.run(
        c"=test",
        b"local weak = setmetatable({}, { __mode = 'vs' })
        for key = 1, 33000 do weak[-key] = true end
        for key = 20000, 33000 do weak[-key] = nil end
        local kept = buffer.create(600000)
        for _ = 1, 3 do make() end
        assert(buffer.len(kept) == 600000 and weak[-1])",
    )
    .unwrap();
}

#[test]
fn a_limit_is_told_as_it_was_set() {
    let mut vm = Vm::new().unwrap();
    for (memory, told) in [
        (3 << 20, "3 MiB"),
        (2500 << 10, "2500 KiB"),
        (3_000_001, "3000001 bytes"),
    ] {
        vm.limit(memory_limit(memory));
        let error = vm
            .run(c"=test", b"local text\ntext = string.rep('x', 1e7)")
            .unwrap_err();
        let expected = format!("test:2: the script needs more memory than its limit of {told}");
        assert_eq!(error, expected);
    }
}

/// With about an eighth of the limit free, garbage is collected in time. With less than a sixteenth, it
/// stops the script, which would otherwise do nothing but collect.
#[test]
fn a_script_needs_room_for_garbage() {
    let mut vm = Vm::new().unwrap();
    vm.limit(memory_limit(16 << 20));
    let mut run_with = |kept: f64| {
        let source = format!(
            "local kept = buffer.create({kept})
            for i = 1, 20000 do local dropped = buffer.create(1000) end"
        );
        vm.run(c"=test", source.as_bytes())
    };
    run_with(14.4e6).unwrap();
    let error = run_with(16.0e6).unwrap_err();
    assert!(error.ends_with("its limit of 16 MiB"), "{error}");
}

#[test]
fn a_memory_limit_names_the_line_in_the_coroutine_that_runs() {
    for start in [
        "coroutine.resume(coroutine.create(fill))",
        "coroutine.wrap(fill)()",
        "pcall(coroutine.resume, coroutine.create(fill))",
        "coroutine.wrap(function() coroutine.wrap(fill)() end)()",
        // The script waits for this one, so its status is the same as of what runs.
        "local outer = coroutine.running()
         coroutine.wrap(function(...) fill(...) end)(outer)",
    ] {
        let source = format!(
            "local function fill()
                local all = {{}}
                while true do
                    table.insert(all, buffer.create(1000))
                end
            end
            {start}"
        );
        for vm in [Vm::new(), Vm::without_native_code()] {
            let mut vm = vm.unwrap();
            vm.limit(memory_limit(4 << 20));
            let error = vm.run(c"=test", source.as_bytes()).unwrap_err();
            assert_eq!(
                error, "test:4: the script needs more memory than its limit of 4 MiB",
                "{start}"
            );
        }
    }
}

#[test]
fn discarded_values_are_reclaimed_within_the_limit() {
    let limits = memory_limit(16 << 20);
    let sources: [&[u8]; 5] = [
        b"local a = buffer.create(9e6) a = nil local b = buffer.create(9e6)",
        b"local a for i = 1, 50 do a = buffer.create(5e6) end",
        b"local a for i = 1, 50 do a = string.rep('x', 5e6) end",
        // The collection has to wait for the next piece, however long that takes.
        b"local a for i = 1, 50 do a = buffer.create(5e6) for _ = 1, 1e5 do end end",
        // Luau makes a table with 's' smaller when it collects.
        b"local weak = setmetatable({}, { __mode = 'vs' })
          for i = 1, 300000 do weak[i % 5000 .. ''] = { i } end",
    ];
    for vm in [Vm::new(), Vm::without_native_code()] {
        let mut vm = vm.unwrap();
        // Garbage from before the limit was set is collected too.
        vm.run(c"=test", b"local a = buffer.create(4e7)").unwrap();
        vm.limit(limits);
        for source in sources {
            vm.run(c"=test", source).unwrap();
        }
    }
}

#[test]
fn a_script_gets_the_function_for_what_it_passes() {
    let mut vm = Vm::new().unwrap();
    vm.offer(
        c"kind",
        Either(
            |_: f64| "number".to_owned(),
            Either(
                |_: &str, _: f64| "text and number".to_owned(),
                Either(
                    |_: &[u8], _: u64| -> u64 { 7 },
                    |_: bool| "yes or no".to_owned(),
                ),
            ),
        ),
    )
    .unwrap();
    vm.offer(c"count", || -> u64 { 3 }).unwrap();
    vm.offer(
        c"taken",
        Either(|| 0.0, Either(|_: f64| 1.0, |_: f64, _: f64| 2.0)),
    )
    .unwrap();
    fn texts(_: Vec<&str>) -> String {
        "texts".to_owned()
    }
    fn bytes(_: Vec<&[u8]>, _: bool) -> String {
        "bytes".to_owned()
    }
    fn text(_: &str, _: Option<f64>) -> String {
        "text".to_owned()
    }
    vm.offer(c"either", Either(texts, Either(bytes, text)))
        .unwrap();
    vm.run(
        c"=test",
        b"assert(either({}) == 'texts' and either({}, true) == 'bytes')
        assert(either('') == 'text' and either('', nil) == 'text' and either('', 3) == 'text')
        assert(kind(1) == 'number')
        assert(kind('1', 2) == 'text and number')
        assert(tostring(kind('1', count())) == '7')
        assert(kind(false) == 'yes or no' and kind(false, 1, 2) == 'yes or no')
        assert(taken() == 0 and taken(5) == 1 and taken(5, 5) == 2 and taken(5, 5, 5) == 0)
        local _, message = pcall(kind, {})
        assert(string.find(message, 'number expected, got table'), message)",
    )
    .unwrap();
}

/// What tells the functions apart must know the same types as what reads an item.
#[test]
fn every_item_is_one_among_several_functions_too() {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"u64", |number: u64| number).unwrap();
    vm.offer(c"same", Either(|_: f64, _: f64| 0.0, |item: Item| item))
        .unwrap();
    vm.run(
        c"=test",
        b"for _, item in { true, 1.5, 'a', u64(1) } :: { any } do assert(same(item) == item) end
        local _, message = pcall(same, {})
        assert(string.find(message, 'got table'), message)",
    )
    .unwrap();
}

/// Counts how often one of them is dropped.
struct Counted;

static DROPPED: AtomicU32 = AtomicU32::new(0);

impl Drop for Counted {
    fn drop(&mut self) {
        DROPPED.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn every_object_is_dropped_once() {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"make", || Object::new(Counted)).unwrap();
    vm.offer(c"take", |_: Object<Counted>| {}).unwrap();
    vm.offer(c"fail", |_: &mut Counted, _: f64| -> () { panic!("no") })
        .unwrap();
    let dropped = || DROPPED.swap(0, Ordering::Relaxed);

    vm.run(c"=test", b"take(make())").unwrap();
    assert_eq!(dropped(), 1);
    // The script is over, so its objects can go, but only the collector knows when.
    vm.run(
        c"=test",
        b"local one = make() pcall(fail, one, 1) pcall(fail, one, {}) take(one) make()",
    )
    .unwrap();
    assert!((1..=2).contains(&DROPPED.load(Ordering::Relaxed)));
    drop(vm);
    assert_eq!(dropped(), 2);
}

#[test]
fn a_collector_that_runs_during_a_call_leaves_the_arguments_alone() {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"make", |text: &str| Object::new(text.to_owned()))
        .unwrap();
    // The first result is only on the stack while the second is made.
    vm.offer(c"join", |a: &String, b: &String| {
        Object::new(format!("{a}{b}"))
    })
    .unwrap();
    vm.offer(c"text", |text: &String| text.clone()).unwrap();
    vm.run(
        c"=test",
        b"local all = make('')
        for i = 1, 20000 do all = join(make('a'), make('b')) end
        assert(text(all) == 'ab')
        assert(gcinfo() < 5000)",
    )
    .unwrap();
}

/// As a program should.
#[global_allocator]
static ALLOCATOR: crate::CountingAllocator = crate::CountingAllocator;

/// One test, because the count is that of the whole process.
#[test]
fn large_objects_that_no_script_can_reach_do_not_pile_up() {
    const MB: usize = 1 << 20;
    thread_local! {
        static ALIVE: Cell<usize> = const { Cell::new(0) };
        static MOST: Cell<usize> = const { Cell::new(0) };
    }
    struct Large(Vec<u8>);
    impl Large {
        fn new(bytes: Vec<u8>) -> Object<Self> {
            ALIVE.set(ALIVE.get() + 1);
            MOST.set(MOST.get().max(ALIVE.get()));
            Object::new(Self(bytes))
        }
    }
    impl Drop for Large {
        fn drop(&mut self) {
            ALIVE.set(ALIVE.get() - 1);
        }
    }
    fn elsewhere<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::spawn(work).join().unwrap()
    }

    let new_vm = || {
        let mut vm = Vm::new().unwrap();
        vm.offer(c"make", |size: u32| {
            Large::new(Vec::with_capacity(size as usize * MB))
        })
        .unwrap();
        vm.offer(c"grow", |large: &mut Large, size: u32| {
            large.0 = Vec::with_capacity(size as usize * MB);
        })
        .unwrap();
        vm.offer(c"take", |_: Object<Large>| {}).unwrap();
        vm.offer(c"drop", |_: Anything| {}).unwrap();
        vm.offer(c"alive", || ALIVE.get() as u32).unwrap();
        vm.offer(c"received", || {
            Large::new(elsewhere(|| Vec::with_capacity(MB)))
        })
        .unwrap();
        vm.offer(c"send", || {
            let bytes = Vec::<u8>::with_capacity(64 * MB);
            elsewhere(move || drop(bytes));
        })
        .unwrap();
        vm.offer(c"too_much", || {
            Vec::<u8>::new().try_reserve(1 << 62).is_err()
        })
        .unwrap();
        vm
    };
    let sources = [
        ("nothing special", "for n = 1, 2000 do make(1) end"),
        (
            "values that grow later, as a map does",
            "for n = 1, 2000 do grow(make(0), 1) end",
        ),
        (
            "values that all grow after they were made",
            "for n = 1, 40 do
                local all = {}
                for n = 1, 50 do all[n] = make(0) end
                for n = 1, 50 do grow(all[n], 1) all[n] = nil end
            end",
        ),
        (
            "memory that another thread asked for",
            "for n = 1, 2000 do received() end",
        ),
        (
            "memory that another thread asked for and this one gave back before",
            "for n = 1, 2000 do take(received()) end for n = 1, 2000 do make(1) end",
        ),
        (
            "memory that another thread gave back before",
            "for n = 1, 100 do send() end for n = 1, 2000 do make(1) end",
        ),
        (
            "an allocation that failed",
            "assert(too_much()) for n = 1, 2000 do make(1) end",
        ),
        (
            "a threshold from a large value that is gone",
            "take(make(400)) for n = 1, 2000 do make(1) end",
        ),
    ];
    for (what, source) in sources {
        MOST.set(0);
        new_vm().run(c"=test", source.as_bytes()).unwrap();
        assert!(MOST.get() < 140, "{} at once with {what}", MOST.get());
    }

    // A function that takes any object does not know whether it has something to drop, so it collects first if that is due.
    // The 100 MB are above the 64 MB of a new VM.
    for function in ["take", "drop"] {
        let source = format!(
            "local function leave(size) grow(make(0), size) end
            local small = make(0)
            leave(100)
            {function}(small)
            assert(alive() == 0, alive())"
        );
        new_vm().run(c"=test", source.as_bytes()).unwrap();
    }

    // A new VM collects for the first time once the program holds 64 MB, and not 64 MB later.
    MOST.set(0);
    new_vm()
        .run(c"=test", b"for n = 1, 100 do make(1) end")
        .unwrap();
    assert!(MOST.get() < 80, "{} at once in a new VM", MOST.get());

    // Another VM of the thread collects only its own, and does not keep this one from doing so.
    let (mut one, mut other) = (new_vm(), new_vm());
    other.offer(c"small", || Object::new(0_u8)).unwrap();
    MOST.set(0);
    for _ in 0..500 {
        one.run(c"=one", b"grow(make(0), 64)").unwrap();
        other.run(c"=other", b"small()").unwrap();
    }
    assert!(MOST.get() < 20, "{} at once", MOST.get());
}

#[test]
fn a_panic_while_an_object_is_dropped_is_no_crash() {
    struct Bomb;
    impl Drop for Bomb {
        fn drop(&mut self) {
            panic!("no")
        }
    }

    let mut vm = Vm::new().unwrap();
    vm.offer(c"make", || Object::new(Bomb)).unwrap();
    vm.offer(c"take", |_: Object<Bomb>| {}).unwrap();
    vm.offer(c"take_both", |_: Object<Bomb>, _: Object<Bomb>| {})
        .unwrap();
    vm.offer(c"drop_both", |_: Anything, _: Anything| {})
        .unwrap();
    // The number is too large for a script, which is an error of Luau while the other result waits.
    vm.offer(c"get_both", || (usize::MAX, Object::new(Bomb)))
        .unwrap();
    vm.offer(c"get_copy_and_bomb", || (Copied(None), Object::new(Bomb)))
        .unwrap();
    vm.run(
        c"=test",
        b"make() local _, message = pcall(take, make())
        assert(string.find(message, 'take: no'), message)
        local _, message = pcall(take_both, make(), make())
        assert(string.find(message, 'take_both: no'), message)
        local _, message = pcall(drop_both, make(), make())
        assert(string.find(message, 'drop_both: no'), message)
        local _, message = pcall(get_both)
        assert(string.find(message, '2^53', 1, true), message)
        local _, message = pcall(get_copy_and_bomb)
        assert(message == 'not enough memory', message)",
    )
    .unwrap();
}

#[test]
fn a_panic_while_an_object_is_dropped_for_lack_of_memory_is_no_crash() {
    struct Bomb;
    impl Drop for Bomb {
        fn drop(&mut self) {
            panic!("no")
        }
    }

    let mut vm = Vm::without_native_code().unwrap();
    vm.offer(c"make", || {
        ALLOCATIONS_LEFT.set(Some(0));
        Object::new(Bomb)
    })
    .unwrap();
    vm.offer(c"refuse_no_more", || ALLOCATIONS_LEFT.set(None))
        .unwrap();
    vm.run(
        c"=test",
        b"local kept, refused = {}, 0
        for n = 1, 2000 do
            local ok, result = pcall(make)
            refuse_no_more()
            kept[n] = result
            if not ok then refused += 1 end
        end
        assert(refused > 0)",
    )
    .unwrap();
}

#[test]
fn the_name_of_a_type_is_without_its_path() {
    trait Shop {
        fn open() -> Object<impl Sized>;
    }
    struct App<'a>(PhantomData<&'a ()>);
    impl Shop for App<'_> {
        fn open() -> Object<impl Sized> {
            struct Basket;
            Object::new(Basket)
        }
    }

    let mut vm = Vm::new().unwrap();
    vm.offer(c"list", || Object::new(vec![String::new()]))
        .unwrap();
    vm.offer(c"of_functions", || Object::new(Vec::<fn() -> u32>::new()))
        .unwrap();
    vm.offer(c"in_a_method", App::open).unwrap();
    vm.offer(c"in_a_closure", || {
        struct Basket;
        Object::new(Basket)
    })
    .unwrap();
    vm.run(
        c"=test",
        b"assert(typeof(list()) == 'Vec')
        assert(typeof(of_functions()) == 'Vec')
        assert(typeof(in_a_method()) == 'Basket')
        assert(typeof(in_a_closure()) == 'Basket')",
    )
    .unwrap();
}

#[test]
fn a_character_can_be_a_parameter_of_a_type() {
    struct Delimiter<const CHARACTER: char>;
    let mut vm = Vm::new().unwrap();
    vm.offer(c"greater", || Object::new(Delimiter::<'>'>))
        .unwrap();
    vm.offer(c"less", || Object::new(Delimiter::<'<'>)).unwrap();
    vm.offer(c"quote", || Object::new(Delimiter::<'\''>))
        .unwrap();
    vm.offer(c"escape", || Object::new(Delimiter::<'\u{1b}'>))
        .unwrap();
    vm.run(
        c"=test",
        b"for _, make in { greater, less, quote, escape } do assert(typeof(make()) == 'Delimiter') end",
    )
    .unwrap();
}

#[test]
fn a_type_without_a_path_keeps_all_of_its_name() {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"pair", || Object::new((String::new(), 1_u32)))
        .unwrap();
    vm.offer(c"array", || Object::new([Cell::new(1.0)]))
        .unwrap();
    vm.offer(c"text", || Object::new("text")).unwrap();
    vm.run(
        c"=test",
        b"assert(typeof(pair()) == '(alloc::string::String, u32)')
        assert(typeof(array()) == '[core::cell::Cell<f64>; 1]')
        assert(typeof(text()) == '&str')",
    )
    .unwrap();
}

#[test]
fn an_object_can_have_any_size_and_alignment() {
    #[repr(align(256))]
    struct Wide([u8; 300]);
    struct Nothing;

    let mut vm = Vm::new().unwrap();
    vm.offer(c"wide", || Object::new(Wide([7; 300]))).unwrap();
    vm.offer(c"last", |wide: &Wide| {
        assert!(ptr::from_ref(wide).is_aligned());
        wide.0[299]
    })
    .unwrap();
    vm.offer(c"nothing", || Object::new(Nothing)).unwrap();
    vm.offer(c"is_wide", Either(|_: &Wide| true, |_: &Nothing| false))
        .unwrap();
    vm.run(
        c"=test",
        b"assert(last(wide()) == 7) assert(is_wide(wide()) and not is_wide(nothing()))
        assert(not pcall(last, nothing()))",
    )
    .unwrap();
}

/// What a script can do to a metatable must not reach the objects of others.
#[test]
fn a_script_cannot_change_what_all_objects_of_a_type_have() {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"make", || Object::new(0)).unwrap();
    vm.run(
        c"=test",
        b"assert(not pcall(function() getmetatable(make()).__index = {} end))
        assert(not pcall(setmetatable, make(), {}))
        assert(not pcall(function() make().name = 1 end))",
    )
    .unwrap();
}

type Map = BTreeMap<Item, Item>;

fn vm_with_maps() -> Vm {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"map", || Object::new(Map::new())).unwrap();
    vm.offer(c"insert", |map: &mut Map, key: Key, value: Item| {
        map.insert(key.0, value)
    })
    .unwrap();
    vm.offer(c"get", |map: &Map, key: Key| map.get(&key.0).cloned())
        .unwrap();
    vm.offer(c"pop", |map: &mut Map| map.pop_first()).unwrap();
    vm.offer(c"hashed", |map: &Map, key: Key| {
        let hashed: HashMap<_, _> = map.iter().collect();
        hashed.get(&key.0).map(|&value| value.clone())
    })
    .unwrap();
    vm.offer(c"drop", |_: Anything| {}).unwrap();
    vm.offer(c"drop_beside", |_: Anything, _: Anything| {})
        .unwrap();
    vm.offer(c"u64", |number: u64| number).unwrap();
    vm.offer(c"i64", |number: i64| number).unwrap();
    vm
}

#[test]
fn items_have_one_order_and_come_back_as_they_were() {
    let source = br##"
        local all = {
            false, true, -math.huge, i64(-9007199254740992) - i64(1), -2.5, i64(-2), -0.5, 0, 0.5, u64(1), 1.5,
            9007199254740992, u64(9007199254740992) + u64(1), u64(0) + 18446744073709549568, 1e300, math.huge,
            "", "\0", "a", "a\0", "b", "\xff",
        }
        local map = map()
        for place = #all, 1, -1 do assert(insert(map, all[place], place) == nil) end
        for place, item in all do
            assert(get(map, item) == place and hashed(map, item) == place, tostring(item))
        end
        for place, item in all do
            local key, value = pop(map)
            assert(rawequal(key, item) and value == place, tostring(item))
        end
        assert(select("#", pop(map)) == 1 and pop(map) == nil)

        for _, same in { { 5, u64(5) }, { i64(5), u64(5) }, { 0, -0 }, { -3, i64(-3) } } do
            insert(map, same[1], "first")
            assert(get(map, same[2]) == "first" and hashed(map, same[2]) == "first")
            assert(insert(map, same[2], "second") == "first")
        end
        insert(map, "nan", 0 / 0)
        assert(get(map, "nan") ~= get(map, "nan"))
    "##;
    vm_with_maps().run(c"=test", source).unwrap();
}

#[test]
fn what_cannot_be_an_item_says_so() {
    for (source, expected) in [
        (
            "insert(map(), 0 / 0, 1)",
            "test:1: invalid argument #2 to 'insert' (NaN cannot be compared)",
        ),
        (
            "insert(map(), 'a', {})",
            "test:1: invalid argument #3 to 'insert' (boolean, number, string, u64 or i64 expected, got table)",
        ),
        (
            "insert(map(), nil, 1)",
            "test:1: invalid argument #2 to 'insert' (boolean, number, string, u64 or i64 expected, got nil)",
        ),
    ] {
        let error = vm_with_maps().run(c"=test", source.as_bytes()).unwrap_err();
        assert_eq!(error, expected);
    }
}

#[test]
fn anything_can_be_dropped_but_an_object_only_once() {
    let source = b"drop(nil) drop(3) drop('a') drop({}) drop(print) drop(newproxy())";
    vm_with_maps().run(c"=test", source).unwrap();
    for (source, expected) in [
        ("drop()", "test:1: missing argument #1"),
        (
            "local map = map() drop(map) get(map, 1)",
            "test:1: invalid argument #1 to 'get' (the BTreeMap is gone, 'drop' took it)",
        ),
        (
            "local map = map() drop(map) drop(map)",
            "test:1: invalid argument #1 to 'drop' (the BTreeMap is gone, 'drop' took it)",
        ),
        (
            "local map = map() drop_beside(map, map)",
            "test:1: invalid argument #2 to 'drop_beside' (this call uses the BTreeMap already)",
        ),
    ] {
        let error = vm_with_maps().run(c"=test", source.as_bytes()).unwrap_err();
        assert_eq!(error, expected);
    }
}

/// Luau only has room for 20 values in a call, unless it is asked for more.
#[test]
fn a_call_can_have_more_results_than_luau_has_room_for() {
    type Two<T> = (T, T);
    type Eight<T> = Two<Two<Two<T>>>;
    fn two<T: Clone>(value: T) -> Two<T> {
        (value.clone(), value)
    }

    let mut vm = Vm::new().unwrap();
    vm.offer(c"many", || -> Eight<Eight<f64>> {
        two(two(two(two(two(two(1.0))))))
    })
    .unwrap();
    vm.run(
        c"=test",
        b"local function deep(n)
            if n > 0 then return deep(n - 1) + 0 end
            return select('#', many())
        end
        for n = 0, 200 do assert(deep(n) == 64) end",
    )
    .unwrap();
}

/// With `getfenv` and `setfenv` a script could read and replace the globals of any function on the stack. As in Lute, scripts have neither.
#[test]
fn no_script_can_reach_the_globals_of_another_function() {
    let mut vm = Vm::new().unwrap();
    vm.run(c"=test", b"assert(getfenv == nil and setfenv == nil)")
        .unwrap();
}
