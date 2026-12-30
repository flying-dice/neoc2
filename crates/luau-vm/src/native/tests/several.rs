//! Optional 64-bit integers, and results that are several values, also so many that their kinds are behind the parameters.

use std::{
    ffi::c_void,
    ptr,
    sync::{
        LazyLock,
        atomic::{AtomicU32, Ordering},
    },
};

use neoc_module::{
    Data, Libraries, Module,
    interface::{
        self, List, OptionalInteger, Payload, Returned,
        kind::{self, ALL_CAN_BE_MISSING, LISTED, several},
        v2,
    },
};

use super::{
    keep, keep_all, module_of, module_with, no_call,
    shop::{Load, run_in, vm_with},
};

fn parts(text: &str) -> (&str, String, Option<u64>) {
    let (first, rest) = text.split_once(' ').unwrap_or((text, ""));
    (first, rest.to_owned(), rest.parse().ok())
}

fn lists(bytes: &[u8]) -> (Vec<String>, Data, Vec<u8>) {
    (vec!["pear".to_owned()], Data::from("plum"), bytes.to_vec())
}

type Eight = (
    u64,
    i64,
    Vec<u8>,
    Option<i64>,
    String,
    bool,
    f64,
    Option<u64>,
);

fn eight(count: Option<u64>) -> Option<Eight> {
    count.map(|count| {
        let bytes = b"\0\xff".to_vec();
        let pears = "pears".to_owned();
        (
            count,
            i64::MIN,
            bytes,
            None,
            pears,
            true,
            2.5,
            Some(u64::MAX),
        )
    })
}

/// The library of these tests, by both interfaces.
static LIBRARY: LazyLock<Libraries> = LazyLock::new(|| {
    Module::new()
        .function("u64", |value: Option<u64>| value)
        .function("i64", |value: Option<i64>| value)
        .function("largest", || u64::MAX)
        .function("smallest", || i64::MIN)
        .function("pair", |one: u64, other: i64| (one, other))
        .function("parts", parts)
        .function("lists", lists)
        .function("plain", |number: f64| (number > 0.0, number, -8_i8))
        .function("borrowed", |length: usize, bytes: &[u8]| {
            (length, bytes.to_vec())
        })
        .function("maybe", |count: Option<u64>| {
            count.map(|count| (count, "pears".to_owned(), None::<i64>))
        })
        .function("too_large", || ("pears".to_owned(), usize::MAX))
        .function_on_thread("u64_on_thread", |value: Option<u64>| value)
        .function_on_thread("maybe_on_thread", |count: Option<i64>| {
            count.map(|count| (count, "pears".to_owned()))
        })
        .function("four", |number: u64, bytes: &[u8]| {
            (number, -1_i64, bytes.to_vec(), None::<u64>)
        })
        .function("eight", eight)
        .function_on_thread("eight_on_thread", eight)
        .function("too_large_of_four", || {
            ("pears".to_owned(), usize::MAX, 1.0, 2.0)
        })
        .function("too_large_in_an_option", || {
            (1.0, "pears".to_owned(), true, 2.0, Some(usize::MAX))
        })
        .function_on_thread("too_large_on_thread", || (1.0, 2.0, 3.0, usize::MAX))
        .function("bruised", |number: f64| -> (f64, f64, f64, f64) {
            panic!("bruised {number}")
        })
        .into_libraries()
});

/// Runs the script with the library, by each interface.
fn run_both(script: &str) {
    for library in [Load::V1(LIBRARY.v1), Load::V2(LIBRARY.v2)] {
        run_in(&mut vm_with(vec![("native", library)]), script).unwrap();
    }
}

#[test]
fn optional_integers_get_through() {
    run_both(
        r##"
        local largest, smallest = native.largest(), native.smallest()
        for _, f in { native.u64, native.u64_on_thread } do
            assert(select("#", f()) == 1 and f() == nil)
            assert(select("#", f(nil)) == 1 and f(nil) == nil)
            assert(tostring(f(0)) == "0" and typeof(f(0)) == "u64")
            assert(f(largest) == largest and tostring(largest) == "18446744073709551615")
            -- A number is taken as by the bindings in a program.
            assert(f(7) == f(f(7)))
        end
        assert(native.i64() == nil and native.i64(smallest) == smallest)
        assert(tostring(smallest) == "-9223372036854775808")
        assert(tostring(native.i64(-1)) == "-1")
        for expected, arguments in {
            ["invalid argument #1 to 'u64' (u64 expected, got string)"] = { native.u64, "1" },
            ["invalid argument #1 to 'u64' (u64 expected, got i64)"] = { native.u64, smallest },
            ["invalid argument #1 to 'i64' (i64 expected, got u64)"] = { native.i64, largest },
            ["invalid argument #1 to 'u64' (whole number from 0 to 18446744073709551615 expected)"] = { native.u64, -1 },
            ["invalid argument #1 to 'i64' (whole number from -9223372036854775808 to 9223372036854775807 expected)"] = { native.i64, 0.5 },
        } do
            local is_ok, problem = pcall(table.unpack(arguments))
            assert(not is_ok and string.find(problem, expected, 1, true), problem)
        end
        "##,
    );
}

#[test]
fn several_results_are_each_given_as_alone() {
    run_both(
        r##"
        local largest, smallest = native.largest(), native.smallest()
        local one, other = native.pair(largest, smallest)
        assert(one == largest and other == smallest and select("#", native.pair(0, 0)) == 2)

        local first, rest, count = native.parts("pears 12")
        assert(first == "pears" and rest == "12" and tostring(count) == "12" and typeof(count) == "u64")
        assert(select("#", native.parts("pears")) == 3 and select(3, native.parts("pears")) == nil)

        local texts, data, bytes = native.lists("\xff\0")
        assert(#texts == 1 and texts[1] == "pear" and data == "plum" and bytes == "\xff\0")
        local is_positive, number, small = native.plain(2.5)
        assert(is_positive == true and number == 2.5 and small == -8)
        local number, bytes = native.borrowed(1, "pears")
        assert(number == 1 and bytes == "pears")
        "##,
    );
}

#[test]
fn several_results_that_are_missing_are_one_nil() {
    run_both(
        r##"
        assert(select("#", native.maybe()) == 1 and native.maybe() == nil)
        local count, name, none = native.maybe(3)
        assert(tostring(count) == "3" and name == "pears" and none == nil)
        assert(select("#", native.maybe(3)) == 3)
        assert(select("#", native.maybe_on_thread()) == 1 and native.maybe_on_thread() == nil)
        local count, name = native.maybe_on_thread(-3)
        assert(tostring(count) == "-3" and name == "pears")
        "##,
    );
}

#[test]
fn a_result_beyond_what_numbers_hold_is_an_error_among_several() {
    run_both(
        r##"
        local is_ok, problem = pcall(native.too_large)
        assert(not is_ok and string.find(problem, "result of 'too_large' is beyond 2^53", 1, true), problem)
        "##,
    );
}

#[test]
fn four_and_eight_results_are_each_given_as_alone() {
    run_both(
        r##"
        local largest, smallest = native.largest(), native.smallest()
        local number, small, bytes, none = native.four(largest, "\xff\0")
        assert(number == largest and tostring(small) == "-1" and typeof(small) == "i64")
        assert(bytes == "\xff\0" and none == nil)
        assert(select("#", native.four(0, "")) == 4)

        for _, f in { native.eight, native.eight_on_thread } do
            assert(select("#", f()) == 1 and f() == nil)
            assert(select("#", f(3)) == 8)
            local count, smallest_one, bytes, none, pears, is_there, number, last = f(3)
            assert(typeof(count) == "u64" and tostring(count) == "3")
            assert(smallest_one == smallest and bytes == "\0\xff" and none == nil)
            assert(pears == "pears" and is_there == true and number == 2.5 and last == largest)
            -- Beside many values, and as arguments of another call.
            local all = { 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, f(3) }
            assert(#all >= 23 and all[21] == count)
            assert(select("#", 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, f(3)) == 24)
        end
        "##,
    );
}

#[test]
fn what_fails_in_one_of_many_results_is_an_error() {
    run_both(
        r##"
        for expected, call in {
            ["result of 'too_large_of_four' is beyond 2^53"] = native.too_large_of_four,
            ["too_large_in_an_option: result is beyond 2^53"] = native.too_large_in_an_option,
            ["result of 'too_large_on_thread' is beyond 2^53"] = native.too_large_on_thread,
            ["bruised: bruised 1"] = function() return native.bruised(1) end,
        } do
            local is_ok, problem = pcall(call)
            assert(not is_ok and string.find(problem, expected, 1, true), problem)
        end
        "##,
    );
}

/// The VM must know the types of integers also if only results that are listed have them.
#[test]
fn integers_among_listed_results_have_their_types() {
    static LIBRARY: LazyLock<Libraries> = LazyLock::new(|| {
        Module::new()
            .function("f", || (1.0, 2.0, 3.0, Some(i64::MIN)))
            .into_libraries()
    });
    for library in [Load::V1(LIBRARY.v1), Load::V2(LIBRARY.v2)] {
        run_in(
            &mut vm_with(vec![("native", library)]),
            r##"
            local _, _, _, smallest = native.f()
            assert(typeof(smallest) == "i64" and tostring(smallest) == "-9223372036854775808")
            "##,
        )
        .unwrap();
    }
}

#[test]
fn integers_among_several_results_have_their_types() {
    static LIBRARY: LazyLock<Libraries> = LazyLock::new(|| {
        Module::new()
            .function("f", || (None::<u64>, Some(i64::MIN)))
            .into_libraries()
    });
    run_in(
        &mut vm_with(vec![("native", Load::V2(LIBRARY.v2))]),
        r##"
        local none, smallest = native.f()
        assert(none == nil and typeof(smallest) == "i64" and tostring(smallest) == "-9223372036854775808")
        "##,
    )
    .unwrap();
}

/// A library of the second interface with one function without parameters.
fn library_with(result: v2::Value, parameters: &'static [v2::Value]) -> &'static v2::Library {
    let functions = keep_all(vec![v2::Function {
        name: List::new(b"f"),
        parameters: List::new(parameters),
        result,
        flags: 0,
        call: no_call,
    }]);
    keep(v2::Library {
        module: v2::Module {
            name: List::new(b""),
            functions: List::new(functions),
            modules: List::new(&[]),
        },
        types: List::new(&[]),
    })
}

fn value(kind: u32) -> v2::Value {
    v2::Value { kind, object: 0 }
}

fn refused(library: Load) -> String {
    run_in(&mut vm_with(vec![("native", library)]), "").unwrap_err()
}

#[test]
fn kinds_of_several_results_that_this_program_does_not_know_are_refused() {
    const TEXT: u32 = kind::TEXT;
    let results = [
        // An item that this program does not know, or does not allow.
        TEXT | 99 << 8,
        99 | TEXT << 8,
        TEXT | kind::ERROR << 8,
        TEXT | kind::PANIC << 8,
        TEXT | kind::OBJECT << 8,
        TEXT | kind::OPTIONAL_OBJECT << 8,
        TEXT | TEXT << 8 | kind::OBJECT_TO_TAKE << 16,
        // One item, none, and a gap.
        TEXT | ALL_CAN_BE_MISSING,
        TEXT << 8,
        ALL_CAN_BE_MISSING,
        TEXT | TEXT << 16,
        // Bits that have no meaning.
        TEXT | TEXT << 8 | 1 << 25,
        TEXT | TEXT << 8 | 1 << 31,
    ];
    let newer = "'f' needs a newer version of neoc";
    for result in results {
        let v1 = module_with(b"f", &[], result, no_call);
        assert!(refused(Load::V1(v1)).contains(newer), "{result:#x}");
        let v2 = library_with(value(result), &[]);
        assert!(refused(Load::V2(v2)).contains(newer), "{result:#x}");
    }

    let pair = several(&[TEXT, TEXT], false);
    let as_parameter = keep_all(vec![value(pair)]);
    let v2 = library_with(value(kind::NOTHING), as_parameter);
    assert!(refused(Load::V2(v2)).contains(newer));
    let parameters = keep_all(vec![pair]);
    let v1 = module_with(b"f", parameters, kind::NOTHING, no_call);
    assert!(refused(Load::V1(v1)).contains(newer));
    let with_object = v2::Value {
        kind: pair,
        object: 1,
    };
    assert!(refused(Load::V2(library_with(with_object, &[]))).contains(newer));
}

/// A function of each interface with these parameters, and the values of a listed result behind them.
fn listed_libraries(
    parameters: &[u32],
    values: &[v2::Value],
    result: u32,
    call: interface::Call,
) -> [Load; 2] {
    let kinds = values.iter().map(|value| value.kind);
    let all = keep_all(parameters.iter().copied().chain(kinds).collect());
    let functions = keep([interface::Function {
        name: List::new(b"f"),
        parameters: List {
            first: all.as_ptr(),
            count: parameters.len(),
        },
        result,
        flags: 0,
        call,
    }]);
    let v1 = module_of(functions);
    let parameters_in_v2 = parameters.iter().map(|&kind| value(kind));
    let all = keep_all(parameters_in_v2.chain(values.iter().copied()).collect());
    let functions = keep_all(vec![v2::Function {
        name: List::new(b"f"),
        parameters: List {
            first: all.as_ptr(),
            count: parameters.len(),
        },
        result: value(result),
        flags: 0,
        call,
    }]);
    let v2 = keep(v2::Library {
        module: v2::Module {
            name: List::new(b""),
            functions: List::new(functions),
            modules: List::new(&[]),
        },
        types: List::new(&[]),
    });
    [Load::V1(v1), Load::V2(v2)]
}

#[test]
fn listed_results_that_this_program_does_not_know_are_refused() {
    const TEXT: u32 = kind::TEXT;
    let newer = "'f' needs a newer version of neoc";
    let texts = [value(TEXT); 9];
    // The kinds of as many values as each of these says are there.
    let results = [
        LISTED,
        LISTED | 1,
        LISTED | 2,
        LISTED | 3,
        LISTED | 9,
        LISTED | 4 | 1 << 8,
        LISTED | 4 | 1 << 16,
        LISTED | 4 | 1 << 26,
        LISTED | 4 | 1 << 31,
    ];
    for result in results {
        for library in listed_libraries(&[], &texts, result, no_call) {
            assert!(refused(library).contains(newer), "{result:#x}");
        }
    }
    let items = [
        kind::NOTHING,
        kind::ERROR,
        kind::PANIC,
        kind::OBJECT_TO_CHANGE,
        kind::OBJECT_TO_TAKE,
        99,
        several(&[TEXT, TEXT], false),
        LISTED | 4,
    ];
    for item in items {
        let values = [value(TEXT), value(TEXT), value(TEXT), value(item)];
        for library in listed_libraries(&[], &values, LISTED | 4, no_call) {
            assert!(refused(library).contains(newer), "{item:#x}");
        }
    }
    // Only the second interface has objects, and this library has no types for them.
    for object in [kind::OBJECT, kind::OPTIONAL_OBJECT] {
        let values = [value(TEXT), value(TEXT), value(TEXT), value(object)];
        let [v1, v2] = listed_libraries(&[], &values, LISTED | 4, no_call);
        assert!(refused(v1).contains(newer), "{object}");
        let missing = "'f' has an object of a type that its module does not have";
        assert!(refused(v2).contains(missing), "{object}");
    }
    // Only the second interface can say it.
    let mut values = [value(TEXT); 4];
    values[3].object = 1;
    let [_, v2] = listed_libraries(&[], &values, LISTED | 4, no_call);
    assert!(refused(v2).contains(newer));

    for library in listed_libraries(&[LISTED | 4], &texts, kind::NOTHING, no_call) {
        assert!(refused(library).contains(newer));
    }
}

const TEXT_AND_OPTIONAL: u32 = several(&[kind::TEXT, kind::OPTIONAL_U64], false);

fn text() -> Payload {
    Payload {
        text: List::new(b"pears"),
    }
}

fn optional(is_there: u64) -> Payload {
    Payload {
        optional: OptionalInteger { bits: 1, is_there },
    }
}

fn values(values: [Payload; 2]) -> Payload {
    Payload {
        several: keep_all(values.into()).as_ptr(),
    }
}

const FOUR: u32 = LISTED | 4;

fn four(last: Payload) -> Payload {
    Payload {
        several: keep_all(vec![text(), text(), text(), last]).as_ptr(),
    }
}

/// One count for each test that looks at it, as tests run at the same time.
static FREED: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

unsafe extern "C" fn count_free(owner: *mut c_void) {
    // SAFETY: the owner that `give` says is one of the counts.
    let freed = unsafe { &*owner.cast::<AtomicU32>() };
    freed.fetch_add(1, Ordering::Relaxed);
}

/// Returns what its argument asks for, which need not be what the function says. Its results are counted in
/// `FREED[TEST]`.
unsafe extern "C" fn give<const TEST: usize>(arguments: *const Payload, result: *mut Returned) {
    // SAFETY: called with one `u32` and room for a result.
    unsafe {
        let (kind, payload) = match (*arguments).unsigned {
            0 => (TEXT_AND_OPTIONAL, values([text(), optional(1)])),
            1 => (TEXT_AND_OPTIONAL, values([text(), optional(2)])),
            2 => (TEXT_AND_OPTIONAL, values([text(), optional(u64::MAX)])),
            3 => (
                TEXT_AND_OPTIONAL,
                Payload {
                    several: ptr::null(),
                },
            ),
            4 => (kind::NOTHING, Payload { unsigned: 0 }),
            5 => (kind::TEXT, text()),
            6 => (kind::OPTIONAL_U64, optional(2)),
            8 => (FOUR, four(optional(1))),
            9 => (FOUR, four(optional(2))),
            10 => (
                FOUR,
                Payload {
                    several: ptr::null(),
                },
            ),
            11 => (LISTED | 5, four(optional(1))),
            // As 7, after the parameters of a listed result.
            12 => {
                let unknown = keep_all(vec![interface::Data {
                    kind: 99,
                    payload: Payload { unsigned: 0 },
                }]);
                let unknown = Payload {
                    data: unknown.as_ptr(),
                };
                let several = keep_all(vec![text(), text(), unknown, text()]).as_ptr();
                (FOUR, Payload { several })
            }
            // The second item is data that this program does not know, so it raises after the first.
            _ => {
                let unknown = keep_all(vec![interface::Data {
                    kind: 99,
                    payload: Payload { unsigned: 0 },
                }]);
                let unknown = Payload {
                    data: unknown.as_ptr(),
                };
                (
                    several(&[kind::TEXT, kind::DATA], false),
                    values([text(), unknown]),
                )
            }
        };
        result.write(Returned {
            kind,
            payload,
            free: Some(count_free),
            owner: (&raw const FREED[TEST]).cast_mut().cast(),
        });
    }
}

#[test]
fn a_result_that_is_not_what_the_function_says_is_an_error_and_freed_once() {
    let mismatch = "'f' did not return what its module says";
    let cases = [
        (TEXT_AND_OPTIONAL, 1, mismatch),
        (TEXT_AND_OPTIONAL, 2, mismatch),
        (TEXT_AND_OPTIONAL, 3, mismatch),
        (TEXT_AND_OPTIONAL, 4, mismatch),
        (TEXT_AND_OPTIONAL, 5, mismatch),
        (kind::OPTIONAL_U64, 6, mismatch),
        (kind::OPTIONAL_U64, 4, mismatch),
        (
            several(&[kind::TEXT, kind::DATA], false),
            7,
            "the native module needs a newer version of neoc",
        ),
    ];
    for (declared, case, expected) in cases {
        let module = module_with(b"f", &[kind::U32], declared, give::<0>);
        FREED[0].store(0, Ordering::Relaxed);
        let script = format!(
            "local is_ok, problem = pcall(native.f, {case})
            assert(not is_ok and string.find(problem, \"{expected}\", 1, true), problem)"
        );
        run_in(&mut vm_with(vec![("native", Load::V1(module))]), &script).unwrap();
        assert_eq!(FREED[0].load(Ordering::Relaxed), 1, "case {case}");
    }

    let can_be_missing = several(&[kind::TEXT, kind::OPTIONAL_U64], true);
    let cases = [
        (
            TEXT_AND_OPTIONAL,
            0,
            "assert(select('#', native.f(0)) == 2)",
        ),
        (
            can_be_missing,
            4,
            "assert(select('#', native.f(4)) == 1 and native.f(4) == nil)",
        ),
    ];
    for (declared, case, script) in cases {
        let module = module_with(b"f", &[kind::U32], declared, give::<0>);
        run_in(&mut vm_with(vec![("native", Load::V1(module))]), script)
            .unwrap_or_else(|error| panic!("case {case}: {error}"));
    }
}

/// As the test above, for results whose kinds are behind the parameters.
#[test]
fn a_listed_result_that_is_not_what_the_function_says_is_an_error_and_freed_once() {
    let mismatch = "'f' did not return what its module says";
    let newer = "the native module needs a newer version of neoc";
    let text = value(kind::TEXT);
    let values = [text, text, text, value(kind::OPTIONAL_U64)];
    let with_data = [text, text, value(kind::DATA), text];
    let cases = [
        (&values, 1, mismatch),
        (&values, 4, mismatch),
        (&values, 9, mismatch),
        (&values, 10, mismatch),
        (&values, 11, mismatch),
        (&with_data, 12, newer),
    ];
    for (values, case, expected) in cases {
        let [library, _] = listed_libraries(&[kind::U32], values, FOUR, give::<1>);
        FREED[1].store(0, Ordering::Relaxed);
        let script = format!(
            "local is_ok, problem = pcall(native.f, {case})
            assert(not is_ok and string.find(problem, \"{expected}\", 1, true), problem)"
        );
        run_in(&mut vm_with(vec![("native", library)]), &script).unwrap();
        assert_eq!(FREED[1].load(Ordering::Relaxed), 1, "case {case}");
    }

    let cases = [
        (FOUR, 8, "assert(select('#', native.f(8)) == 4)"),
        (
            FOUR | ALL_CAN_BE_MISSING,
            4,
            "assert(select('#', native.f(4)) == 1)",
        ),
    ];
    for (declared, case, script) in cases {
        for library in listed_libraries(&[kind::U32], &values, declared, give::<1>) {
            FREED[1].store(0, Ordering::Relaxed);
            run_in(&mut vm_with(vec![("native", library)]), script)
                .unwrap_or_else(|error| panic!("case {case}: {error}"));
            assert_eq!(FREED[1].load(Ordering::Relaxed), 1, "case {case}");
        }
    }
}
