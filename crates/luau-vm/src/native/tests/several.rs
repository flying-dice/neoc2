//! Optional 64-bit integers, and results that are several values.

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
        kind::{self, ALL_CAN_BE_MISSING, several},
        v2,
    },
};

use super::{
    keep, keep_all, module_with, no_call,
    shop::{Load, run_in, vm_with},
};

fn parts(text: &str) -> (&str, String, Option<u64>) {
    let (first, rest) = text.split_once(' ').unwrap_or((text, ""));
    (first, rest.to_owned(), rest.parse().ok())
}

fn lists(bytes: &[u8]) -> (Vec<String>, Data, Vec<u8>) {
    (vec!["pear".to_owned()], Data::from("plum"), bytes.to_vec())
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

static FREED: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn count_free(_: *mut c_void) {
    FREED.fetch_add(1, Ordering::Relaxed);
}

/// Returns what its argument asks for, which need not be what the function says.
unsafe extern "C" fn give(arguments: *const Payload, result: *mut Returned) {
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
            owner: ptr::null_mut(),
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
        let module = module_with(b"f", &[kind::U32], declared, give);
        FREED.store(0, Ordering::Relaxed);
        let script = format!(
            "local is_ok, problem = pcall(native.f, {case})
            assert(not is_ok and string.find(problem, \"{expected}\", 1, true), problem)"
        );
        run_in(&mut vm_with(vec![("native", Load::V1(module))]), &script).unwrap();
        assert_eq!(FREED.load(Ordering::Relaxed), 1, "case {case}");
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
        let module = module_with(b"f", &[kind::U32], declared, give);
        run_in(&mut vm_with(vec![("native", Load::V1(module))]), script)
            .unwrap_or_else(|error| panic!("case {case}: {error}"));
    }
}
