//! Calls the functions through their `extern "C"` form, as `neoc` does.

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use super::{Either, Exact, Function, Inner, catch_panic, give_text, into_data, together};
use crate::{
    Data, ErrorCode, Item, Key, Module, Object, ScriptObject,
    data::KeptData,
    interface::{self, List, Payload, Returned, kind},
    room::NO_ROOM,
};

/// Calls the only function of a module with these values, each in the form that the function says it takes. What the script
/// does not pass is `Nothing`, and what it passes beyond the places is dropped.
fn call(module: Module, arguments: &[Data]) -> Result<Data, String> {
    let module = module.into_library();
    // SAFETY: the module is there forever, and the arguments stay until the result is freed.
    unsafe {
        let function = &module.functions.items()[0];
        let mut kept = KeptData::default();
        let mut given = arguments.to_vec();
        given.resize(function.parameters.count.max(given.len()), Data::Nothing);
        let payloads: Vec<_> = function
            .parameters
            .items()
            .iter()
            .zip(&given)
            .map(|(&of, value)| {
                let data = value.to_interface(&mut kept, 0).unwrap();
                match of {
                    kind::DATA => Payload {
                        data: kept.pointer_to(data),
                    },
                    kind::U8 | kind::U16 | kind::U32 | kind::U64 | kind::USIZE => Payload {
                        unsigned: data.payload.number as u64,
                    },
                    kind::I8 | kind::I16 | kind::I32 | kind::I64 | kind::ISIZE => Payload {
                        signed: data.payload.number as i64,
                    },
                    _ => data.payload,
                }
            })
            .collect();
        let mut returned = std::mem::MaybeUninit::<Returned>::uninit();
        (function.call)(payloads.as_ptr(), returned.as_mut_ptr());
        let returned = returned.assume_init();
        let result = read(&returned);
        if let Some(free) = returned.free {
            free(returned.owner);
        }
        result
    }
}

/// # Safety
/// It must be what a call has returned.
unsafe fn read(returned: &Returned) -> Result<Data, String> {
    let payload = returned.payload;
    // SAFETY: as above, and the kind says which field it is.
    unsafe {
        let text = |text: List<u8>| String::from_utf8(text.items().to_vec()).unwrap();
        Ok(match returned.kind {
            kind::PANIC => return Err(text(payload.text)),
            kind::ERROR => {
                let named = payload.map.items().iter();
                let named: Vec<_> = named.map(|one| text(one.value.payload.text)).collect();
                return Err(named.join(": "));
            }
            kind::DATA => Data::from_interface(&*payload.data),
            kind::NOTHING => Data::Nothing,
            kind::TEXT => Data::Text(text(payload.text)),
            kind::BYTES => Data::Bytes(payload.text.items().to_vec()),
            kind::F64 => Data::Number(payload.number),
            kind::BOOL => Data::Boolean(payload.unsigned != 0),
            kind::U8 | kind::U16 | kind::U32 | kind::U64 | kind::USIZE => {
                Data::Number(payload.unsigned as f64)
            }
            kind::I8 | kind::I16 | kind::I32 | kind::I64 | kind::ISIZE => {
                Data::Number(payload.signed as f64)
            }
            other => panic!("kind {other}"),
        })
    }
}

fn of<F, Arguments, R>(function: F) -> Module
where
    F: for<'call> Function<'call, Arguments, R> + Sync + 'static,
{
    Module::new().function("f", function)
}

fn list(items: &[Data]) -> Data {
    Data::List(items.to_vec())
}

fn wrong(place: usize, expected: &str) -> Result<Data, String> {
    Err(format!("invalid argument #{place} ({expected})"))
}

#[test]
fn what_a_script_leaves_out_is_none() {
    let show = || {
        of(
            |a: Option<f64>, b: Option<bool>, c: Option<&str>, d: Option<&[u8]>| {
                format!("{a:?} {b:?} {c:?} {d:?}")
            },
        )
    };
    let all = [1.5.into(), true.into(), "é".into(), "x".into()];
    assert_eq!(
        call(show(), &all),
        Ok("Some(1.5) Some(true) Some(\"é\") Some([120])".into())
    );
    assert_eq!(call(show(), &[]), Ok("None None None None".into()));
    assert_eq!(
        call(show(), &["1".into()]),
        wrong(1, "number expected, got string")
    );
    assert_eq!(
        call(show(), &[Data::Nothing, 0.0.into()]),
        wrong(2, "boolean expected, got number")
    );
    assert_eq!(
        call(
            show(),
            &[Data::Nothing, Data::Nothing, Data::Bytes(vec![0xff])]
        ),
        wrong(3, "UTF-8 text expected")
    );
    assert_eq!(
        call(show(), &[Data::Nothing, Data::Nothing, list(&[])]),
        wrong(3, "string expected, got table")
    );
}

#[test]
fn an_exact_argument_takes_no_number_for_a_text_and_no_text_for_a_number() {
    let parameters = of(|_: Exact<&str>, _: Exact<u8>| 1.0).into_library();
    // SAFETY: the module is there forever.
    let parameters = unsafe { parameters.functions.items()[0].parameters.items() };
    assert_eq!(parameters, [kind::DATA, kind::DATA]);

    let show = || of(|text: Exact<&str>, number: Exact<u8>| format!("{} {}", text.0, number.0));
    assert_eq!(call(show(), &["1".into(), 1.0.into()]), Ok("1 1".into()));
    assert_eq!(
        call(show(), &[1.0.into(), 1.0.into()]),
        wrong(1, "string expected, got number")
    );
    assert_eq!(
        call(show(), &["a".into(), "1".into()]),
        wrong(2, "number expected, got string")
    );
    assert_eq!(
        call(show(), &["a".into(), 256.0.into()]),
        wrong(2, "whole number from 0 to 255 expected")
    );
    assert_eq!(call(show(), &[]), wrong(1, "string expected, got nil"));
}

#[test]
fn exact_arguments_in_an_either() {
    let choose = || {
        of(Either(
            |number: Exact<f64>| number.0,
            |text: Exact<&str>| text.0.to_owned(),
        ))
    };
    assert_eq!(call(choose(), &[2.0.into()]), Ok(2.0.into()));
    assert_eq!(call(choose(), &["2".into()]), Ok("2".into()));
    assert_eq!(
        call(choose(), &[true.into()]),
        wrong(1, "number expected, got boolean")
    );
}

#[test]
fn small_whole_numbers_have_a_range() {
    let next = || of(|number: Option<u8>| number.map(|number| number.wrapping_add(1)));
    assert_eq!(call(next(), &[254.0.into()]), Ok(255.0.into()));
    assert_eq!(call(next(), &[(-0.0).into()]), Ok(1.0.into()));
    assert_eq!(call(next(), &[]), Ok(Data::Nothing));
    for number in [256.0, -1.0, 0.5, f64::NAN, f64::INFINITY] {
        assert_eq!(
            call(next(), &[number.into()]),
            wrong(1, "whole number from 0 to 255 expected")
        );
    }
    let same = || of(|number: Option<i16>| number);
    assert_eq!(call(same(), &[(-32768.0).into()]), Ok((-32768.0).into()));
    assert_eq!(
        call(same(), &[32768.0.into()]),
        wrong(1, "whole number from -32768 to 32767 expected")
    );
}

#[test]
fn positions_end_where_numbers_stop_being_exact() {
    const LARGEST: f64 = (1_u64 << 53) as f64;
    let same = || of(|number: Option<usize>| number);
    assert_eq!(call(same(), &[LARGEST.into()]), Ok(LARGEST.into()));
    for number in [-1.0, 0.5, LARGEST * 2.0, f64::NAN] {
        assert_eq!(
            call(same(), &[number.into()]),
            wrong(1, "whole number from 0 to 9007199254740992 expected")
        );
    }
    assert_eq!(
        call(of(|number: Option<isize>| number), &[0.5.into()]),
        wrong(
            1,
            "whole number from -9007199254740992 to 9007199254740992 expected"
        )
    );
    assert_eq!(
        call(of(|| Some(usize::MAX)), &[]),
        Err(format!("result is beyond 2^53: {}", usize::MAX))
    );
    assert_eq!(
        call(of(|| Some(isize::MIN)), &[]),
        Err(format!("result is beyond 2^53: {}", isize::MIN))
    );
}

#[test]
fn lists_of_texts() {
    let texts = || of(|words: Vec<&str>| words.join("+"));
    assert_eq!(
        call(texts(), &[list(&["a".into(), "b".into()])]),
        Ok("a+b".into())
    );
    // As `luau-vm`, which only counts the places of a table.
    let map = Data::Map([("a".to_owned(), "b".into())].into());
    assert_eq!(call(texts(), &[map]), Ok("".into()));
    assert_eq!(call(texts(), &[]), wrong(1, "table expected, got nil"));
    assert_eq!(
        call(texts(), &["a".into()]),
        wrong(1, "table expected, got string")
    );
    assert_eq!(
        call(texts(), &[list(&["a".into(), 1.0.into()])]),
        wrong(1, "string expected at 2, got number")
    );
    assert_eq!(
        call(texts(), &[list(&[Data::Bytes(vec![0xff])])]),
        wrong(1, "UTF-8 text expected at 1")
    );
    let bytes = of(|parts: Option<Vec<&[u8]>>| parts.map(|parts| parts.concat()));
    let parts = list(&[Data::Bytes(vec![0xff]), "a".into()]);
    assert_eq!(call(bytes, &[parts]), Ok(Data::Bytes(vec![0xff, b'a'])));
}

#[test]
fn optional_results_of_every_kind() {
    assert_eq!(
        call(of(|| Some(vec![0xff_u8])), &[]),
        Ok(Data::Bytes(vec![0xff]))
    );
    fn borrowed(bytes: &[u8]) -> Option<&[u8]> {
        Some(bytes)
    }
    assert_eq!(
        call(of(borrowed), &[Data::Bytes(vec![0xfe])]),
        Ok(Data::Bytes(vec![0xfe]))
    );
    assert_eq!(
        call(of(|| Some(vec!["a".to_owned()])), &[]),
        Ok(list(&["a".into()]))
    );
    assert_eq!(
        call(of(|| Some(vec![vec![0xff_u8]])), &[]),
        Ok(list(&[Data::Bytes(vec![0xff])]))
    );
    assert_eq!(call(of(|| None::<u32>), &[]), Ok(Data::Nothing));
}

#[test]
fn either_gives_a_script_the_function_for_what_it_passed() {
    let one = || {
        of(Either(
            |number: u8| u32::from(number) + 1,
            |text: &str| text.to_owned(),
        ))
    };
    assert_eq!(call(one(), &[1.0.into()]), Ok(2.0.into()));
    assert_eq!(call(one(), &["a".into()]), Ok("a".into()));
    // Only the kinds count, so the range is an error of the first.
    assert_eq!(
        call(one(), &[256.0.into()]),
        wrong(1, "whole number from 0 to 255 expected")
    );
    // If neither fits, the first one says so.
    assert_eq!(
        call(one(), &[true.into()]),
        wrong(1, "number expected, got boolean")
    );
    let utf8 = call(one(), &[Data::Bytes(vec![0xff])]);
    assert_eq!(utf8, wrong(1, "UTF-8 text expected"));
}

#[test]
fn either_in_either_gives_the_first_function_that_fits() {
    let of_three = || {
        of(Either(
            |_: &str, _: f64| 1.0,
            Either(|_: &str, _: bool| 2.0, |_: f64, _: Option<f64>| 3.0),
        ))
    };
    assert_eq!(call(of_three(), &["a".into(), 0.0.into()]), Ok(1.0.into()));
    assert_eq!(call(of_three(), &["a".into(), true.into()]), Ok(2.0.into()));
    assert_eq!(call(of_three(), &[0.0.into()]), Ok(3.0.into()));
    // No kinds fit, so the first one says so.
    assert_eq!(
        call(of_three(), &[true.into()]),
        wrong(1, "string expected, got boolean")
    );
    // Both fit a `nil`.
    let both = || of(Either(|_: Option<f64>| 1.0, |_: Option<&str>| 2.0));
    assert_eq!(call(both(), &[]), Ok(1.0.into()));
    assert_eq!(call(both(), &["a".into()]), Ok(2.0.into()));
}

#[test]
fn either_keeps_the_kinds_only_if_there_is_nothing_to_choose() {
    fn kinds(module: Module) -> (Vec<u32>, u32) {
        // SAFETY: the module is there forever.
        unsafe {
            let function: &interface::Function = &module.into_library().functions.items()[0];
            (function.parameters.items().to_vec(), function.result)
        }
    }
    let same = of(Either(|_: &str, _: f64| 1.0, |_: &str, _: f64| 2.0));
    assert_eq!(kinds(same), (vec![kind::TEXT, kind::F64], kind::F64));
    let one_differs = of(Either(|_: &str, _: f64| 1.0, |_: &str, _: bool| 2.0));
    assert_eq!(
        kinds(one_differs),
        (vec![kind::DATA, kind::DATA], kind::F64)
    );
    // Both are plain data, but of different types.
    let optional = of(Either(
        |_: &str, _: Option<f64>| 1.0,
        |_: &str, _: Option<&str>| 2.0,
    ));
    assert_eq!(kinds(optional), (vec![kind::DATA, kind::DATA], kind::F64));
    let wide = of(Either(
        |number: u64, _: f64| number,
        |number: u64, _: f64| number,
    ));
    assert_eq!(kinds(wide), (vec![kind::U64, kind::F64], kind::U64));
}

#[test]
fn either_chooses_by_what_the_script_passed_at_every_place() {
    let two = || of(Either(|_: f64, _: f64| 1.0, |_: f64, _: &str| 2.0));
    assert_eq!(call(two(), &[1.0.into(), 2.0.into()]), Ok(1.0.into()));
    assert_eq!(call(two(), &[1.0.into(), "2".into()]), Ok(2.0.into()));
    assert_eq!(
        call(two(), &["1".into(), "2".into()]),
        wrong(1, "number expected, got string")
    );
    let optional = Either(
        |_: &str, _: Option<f64>| 1.0,
        |_: &str, _: Option<&str>| 2.0,
    );
    assert_eq!(
        call(of(optional), &[1.0.into(), "x".into()]),
        wrong(1, "string expected, got number")
    );
    // The inner two have the same kinds, and read plain data all the same.
    let nested = || {
        of(Either(
            Either(|_: f64, _: f64| 1.0, |_: f64, _: f64| 2.0),
            |_: f64, _: &str| 3.0,
        ))
    };
    assert_eq!(call(nested(), &[1.0.into(), 2.0.into()]), Ok(1.0.into()));
    assert_eq!(call(nested(), &[1.0.into(), "2".into()]), Ok(3.0.into()));
    assert_eq!(
        call(nested(), &["1".into(), "2".into()]),
        wrong(1, "number expected, got string")
    );
}

#[test]
fn a_result_that_differs_becomes_data() {
    let two = |result: Module| call(result, &[true.into()]);
    let other = |_: f64| String::new();
    let nothing = of(Either(|_: bool| (), |_: f64| ()));
    assert_eq!(two(nothing), Ok(Data::Nothing));
    assert_eq!(two(of(Either(|flag: bool| flag, other))), Ok(true.into()));
    assert_eq!(two(of(Either(|_: bool| -3_i8, other))), Ok((-3.0).into()));
    assert_eq!(two(of(Either(|_: bool| 7_usize, other))), Ok(7.0.into()));
    assert_eq!(
        two(of(Either(|_: bool| usize::MAX, other))),
        Err(format!("result is beyond 2^53: {}", usize::MAX))
    );
    assert_eq!(
        two(of(Either(|_: bool| vec![0xff_u8], other))),
        Ok(Data::Bytes(vec![0xff]))
    );
    assert_eq!(
        two(of(Either(|_: bool| vec!["a".to_owned()], other))),
        Ok(list(&["a".into()]))
    );
    assert_eq!(
        two(of(Either(|_: bool| vec![vec![0xff_u8]], other))),
        Ok(list(&[Data::Bytes(vec![0xff])]))
    );
    assert_eq!(two(of(Either(|_: bool| Some(1_u8), other))), Ok(1.0.into()));
}

#[test]
fn a_panic_in_an_either_is_the_error() {
    let fails = of(Either(
        |_: f64| 1.0,
        |name: &str| -> String { panic!("no {name}") },
    ));
    assert_eq!(call(fails, &["plum".into()]), Err("no plum".to_owned()));
}

#[test]
fn what_a_function_returned_is_freed_once() {
    static FREED: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn count(_: *mut std::ffi::c_void) {
        FREED.fetch_add(1, SeqCst);
    }
    let inner = Returned {
        kind: kind::F64,
        payload: Payload { number: 1.0 },
        free: Some(count),
        owner: std::ptr::null_mut(),
    };
    let data = into_data(inner);
    assert_eq!(FREED.load(SeqCst), 0);
    // SAFETY: it was returned just now, and is freed once.
    unsafe { data.free.unwrap()(data.owner) };
    assert_eq!(FREED.load(SeqCst), 1);
}

#[test]
fn a_refused_argument_leaves_an_object_that_is_to_change_alone() {
    static DROPPED: AtomicUsize = AtomicUsize::new(0);
    struct Basket(u32);
    impl Drop for Basket {
        fn drop(&mut self) {
            DROPPED.fetch_add(1, SeqCst);
        }
    }
    impl ScriptObject for Basket {
        const NAME: &'static str = "Basket";
    }
    let module = of(|basket: &mut Basket, more: Option<u32>| {
        basket.0 += more.unwrap_or(1);
        basket.0
    })
    .into_library();
    let basket = Box::into_raw(Box::new(Basket(0)));
    let put = |more: Data| {
        let mut kept = KeptData::default();
        let more = more.to_interface(&mut kept, 0).unwrap();
        let payloads = [
            Payload {
                object: basket.cast(),
            },
            Payload {
                data: kept.pointer_to(more),
            },
        ];
        let mut returned = std::mem::MaybeUninit::<Returned>::uninit();
        // SAFETY: the payloads are of the kinds of the function, and stay until the result is freed.
        unsafe {
            (module.functions.items()[0].call)(payloads.as_ptr(), returned.as_mut_ptr());
            let returned = returned.assume_init();
            let result = read(&returned);
            if let Some(free) = returned.free {
                free(returned.owner);
            }
            result
        }
    };
    assert_eq!(put(2.0.into()), Ok(2.0.into()));
    assert_eq!(put("pear".into()), wrong(2, "number expected, got string"));
    assert_eq!(put(Data::Nothing), Ok(3.0.into()));
    assert_eq!(DROPPED.load(SeqCst), 0);
    // SAFETY: made with a `Box` above, and no call uses it any more.
    drop(unsafe { Box::from_raw(basket) });
}

struct SoldOut;

impl std::fmt::Display for SoldOut {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("there are no pears")
    }
}

impl ErrorCode for SoldOut {
    fn code(&self) -> &str {
        "sold_out"
    }
}

/// Calls the only function of the module with these payloads, and gives what it returns to `look`, which `free` follows.
fn with_result<T>(module: Module, payloads: &[Payload], look: impl FnOnce(&Returned) -> T) -> T {
    let module = module.into_library();
    let mut returned = std::mem::MaybeUninit::<Returned>::uninit();
    // SAFETY: the callers give payloads of the kinds of the function, which stay until this returns.
    unsafe {
        (module.functions.items()[0].call)(payloads.as_ptr(), returned.as_mut_ptr());
        let returned = returned.assume_init();
        let seen = look(&returned);
        if let Some(free) = returned.free {
            free(returned.owner);
        }
        seen
    }
}

fn optional(value: Option<u64>) -> Payload {
    Payload {
        optional: value.into(),
    }
}

/// The values of several results.
///
/// # Safety
/// The result must be one of these, and not be freed while they are used.
unsafe fn items(returned: &Returned) -> Vec<Payload> {
    let count = kind::items_of(returned.kind)
        .into_iter()
        .take_while(|&item| item != kind::NOTHING)
        .count();
    // SAFETY: as above.
    unsafe { std::slice::from_raw_parts(returned.payload.several, count).to_vec() }
}

/// # Safety
/// It must be the payload of a text, which is there while the result of this is used.
unsafe fn text_of<'a>(payload: Payload) -> &'a str {
    // SAFETY: as above.
    unsafe { str::from_utf8(payload.text.items()).unwrap() }
}

#[test]
fn the_kind_of_several_results_says_them_all() {
    let two = kind::several(&[kind::TEXT, kind::U64], true);
    assert_eq!(two, 5 | 10 << 8 | 1 << 24);
    assert_eq!(kind::items_of(two), [kind::TEXT, kind::U64, kind::NOTHING]);
    let three = kind::several(&[kind::BOOL, kind::DATA, kind::OPTIONAL_I64], false);
    assert_eq!(
        kind::items_of(three),
        [kind::BOOL, kind::DATA, kind::OPTIONAL_I64]
    );
    assert!(kind::is_several(two) && kind::is_several(three));
    assert!(!kind::is_several(kind::OPTIONAL_I64));
}

#[test]
fn the_kinds_of_more_than_three_results_are_behind_the_parameters() {
    let four = [kind::U32, kind::TEXT, kind::TEXT, kind::OPTIONAL_U64];
    let declared = kind::several(&four, true);
    assert_eq!(declared, kind::LISTED | kind::ALL_CAN_BE_MISSING | 4);
    assert_eq!(kind::listed_count(declared), 4);
    assert_eq!(kind::listed_count(kind::several(&four[..3], true)), 0);
    assert!(kind::is_several(declared) && !kind::can_be_entry(declared));

    let libraries = Module::new()
        .function("f", |one: u32, name: &str| {
            Some((one, name.to_owned(), name.to_owned(), None::<u64>))
        })
        .function("none", || (1_u8, 2_u8, 3_u8, 4_u8, 5_u8, 6_u8, 7_u8, true))
        .into_libraries();
    // SAFETY: the libraries are there forever, with the kinds behind the parameters.
    unsafe {
        let [f, none] = libraries.v1.functions.items() else {
            panic!("two functions");
        };
        assert_eq!(f.result, declared);
        assert_eq!(f.parameters.items(), [kind::U32, kind::TEXT]);
        assert_eq!(f.parameters.behind(4), four);
        assert_eq!((none.parameters.count, none.result), (0, kind::LISTED | 8));
        let mut eight = [kind::U8; 8];
        eight[7] = kind::BOOL;
        assert_eq!(none.parameters.behind(8), eight);

        let [f, none] = libraries.v2.module.functions.items() else {
            panic!("two functions");
        };
        assert_eq!((f.result.kind, f.result.object), (declared, 0));
        assert_eq!(f.parameters.items().len(), 2);
        let values = f.parameters.behind(4);
        assert!(values.iter().all(|value| value.object == 0));
        assert!(values.iter().map(|value| value.kind).eq(four));
        let values = none.parameters.behind(8);
        assert!(values.iter().map(|value| value.kind).eq(eight));
    }
}

#[test]
fn an_optional_integer_is_the_bits_and_a_word() {
    fn kind_and_optional(returned: &Returned) -> (u32, u64, u64) {
        // SAFETY: the kind of the callers is one of an optional integer.
        let optional = unsafe { returned.payload.optional };
        (returned.kind, optional.bits, optional.is_there)
    }

    let unsigned = || of(|value: Option<u64>| value);
    for value in [None, Some(0), Some(u64::MAX)] {
        let expected = (
            kind::OPTIONAL_U64,
            value.unwrap_or(0),
            value.is_some().into(),
        );
        assert_eq!(
            with_result(unsigned(), &[optional(value)], kind_and_optional),
            expected
        );
    }
    let signed = || of(|value: Option<i64>| value);
    let smallest = i64::MIN.cast_unsigned();
    for value in [None, Some(smallest)] {
        let expected = (
            kind::OPTIONAL_I64,
            value.unwrap_or(0),
            value.is_some().into(),
        );
        assert_eq!(
            with_result(signed(), &[optional(value)], kind_and_optional),
            expected
        );
    }
}

#[test]
fn several_results_come_in_their_order() {
    fn split(text: &str) -> (&str, String, Option<u64>) {
        let (first, rest) = text.split_once(' ').unwrap_or((text, ""));
        (first, rest.to_owned(), rest.parse().ok())
    }
    let text = Payload {
        text: List::new(b"pears 12"),
    };
    with_result(of(split), &[text], |returned| {
        let declared = kind::several(&[kind::TEXT, kind::TEXT, kind::OPTIONAL_U64], false);
        assert_eq!(returned.kind, declared);
        // SAFETY: of the kinds just checked, before the result is freed.
        unsafe {
            let [first, rest, count] = items(returned).try_into().ok().unwrap();
            assert_eq!(text_of(first), "pears");
            // Borrowed from the argument, not copied.
            assert_eq!(first.text.first, text.text.first);
            assert_eq!(text_of(rest), "12");
            assert_eq!((count.optional.bits, count.optional.is_there), (12, 1));
        }
    });
}

#[test]
fn several_results_can_be_missing_together() {
    let find = || of(|count: Option<u64>| count.map(|count| (count, "pears".to_owned())));
    let declared = kind::several(&[kind::U64, kind::TEXT], true);
    let module = find().into_library();
    // SAFETY: the module is there forever.
    assert_eq!(unsafe { module.functions.items() }[0].result, declared);
    with_result(find(), &[optional(None)], |returned| {
        assert_eq!(returned.kind, kind::NOTHING);
        assert!(returned.free.is_none());
    });
    with_result(find(), &[optional(Some(3))], |returned| {
        assert_eq!(returned.kind, declared);
        // SAFETY: of the kinds just checked, before the result is freed.
        unsafe {
            let [count, name] = items(returned).try_into().ok().unwrap();
            assert_eq!(count.unsigned, 3);
            assert_eq!(text_of(name), "pears");
        }
    });
}

#[test]
fn several_results_can_be_in_the_ok_of_a_result() {
    let sell = || {
        of(|count: bool| match count {
            true => Ok((1.0, "pears".to_owned())),
            false => Err(SoldOut),
        })
    };
    let count = |count: bool| {
        [Payload {
            unsigned: count.into(),
        }]
    };
    with_result(sell(), &count(true), |returned| {
        assert_eq!(
            returned.kind,
            kind::several(&[kind::F64, kind::TEXT], false)
        );
    });
    with_result(sell(), &count(false), |returned| {
        assert_eq!(returned.kind, kind::ERROR);
    });
}

/// Counts what is dropped of it.
struct Counted(&'static AtomicUsize);

impl AsRef<[u8]> for Counted {
    fn as_ref(&self) -> &[u8] {
        b"pears"
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_add(1, SeqCst);
    }
}

fn counted(dropped: &'static AtomicUsize) -> Inner {
    Inner::without_object(give_text(kind::TEXT, Counted(dropped)))
}

#[test]
fn what_several_results_own_is_freed_once() {
    static DROPPED: AtomicUsize = AtomicUsize::new(0);
    let declared = kind::several(&[kind::TEXT, kind::TEXT], false);
    let returned = together(declared, [counted(&DROPPED), counted(&DROPPED)]);
    assert_eq!(DROPPED.load(SeqCst), 0);
    drop(Inner::without_object(returned));
    assert_eq!(DROPPED.load(SeqCst), 2);
}

#[test]
fn an_item_that_fails_is_the_result_and_frees_the_others() {
    static DROPPED: AtomicUsize = AtomicUsize::new(0);
    let declared = kind::several(&[kind::TEXT, kind::TEXT, kind::TEXT], false);
    let failed = Inner::without_object(give_text(kind::PANIC, Counted(&DROPPED)));
    let returned = together(declared, [counted(&DROPPED), failed, counted(&DROPPED)]);
    assert_eq!(returned.kind, kind::PANIC);
    assert_eq!(DROPPED.load(SeqCst), 2);
    drop(Inner::without_object(returned));
    assert_eq!(DROPPED.load(SeqCst), 3);
}

/// Data that is deeper than any that `neoc` takes, which fails when it is converted.
fn too_deep_data() -> Data {
    (0..=interface::DEEPEST_DATA).fold(Data::Nothing, |data, _| Data::List(vec![data]))
}

/// An object that counts its drops, and then panics, which must not leave the destructor.
struct Fragile(&'static AtomicUsize);

impl Drop for Fragile {
    fn drop(&mut self) {
        self.0.fetch_add(1, SeqCst);
        panic!("it broke");
    }
}

impl ScriptObject for Fragile {
    const NAME: &'static str = "Fragile";
}

#[test]
fn a_value_that_fails_frees_the_objects_of_the_others_once() {
    static DROPPED: AtomicUsize = AtomicUsize::new(0);
    let fragile = || Object::new(Fragile(&DROPPED));
    let fail = of(move || {
        (
            Object::new(Fragile(&DROPPED)),
            too_deep_data(),
            Some(Object::new(Fragile(&DROPPED))),
            None::<Object<Fragile>>,
        )
    });
    with_result(fail, &[], |returned| {
        assert_eq!(returned.kind, kind::PANIC);
        assert_eq!(DROPPED.load(SeqCst), 2);
    });
    assert_eq!(DROPPED.load(SeqCst), 2);
    // A result that is complete leaves its objects to `neoc`.
    let pair = of(move || (fragile(), 1.0));
    let mut object = std::ptr::null_mut();
    with_result(pair, &[], |returned| {
        assert_eq!(
            returned.kind,
            kind::several(&[kind::OBJECT, kind::F64], false)
        );
        // SAFETY: of the kind just checked.
        object = unsafe { (*returned.payload.several).object };
    });
    assert_eq!(DROPPED.load(SeqCst), 2);
    // SAFETY: it was made as `Object` makes it, and nothing else frees it.
    drop(unsafe { Box::from_raw(object.cast::<std::mem::ManuallyDrop<Fragile>>()) });
}

#[test]
fn a_later_item_that_is_beyond_plain_numbers_is_the_error() {
    let large = || of(|| ("pears".to_owned(), Some(usize::MAX)));
    with_result(large(), &[], |returned| {
        assert_eq!(returned.kind, kind::PANIC);
        // SAFETY: a panic is a text.
        let message = unsafe { text_of(returned.payload) };
        assert!(message.starts_with("result is beyond 2^53"), "{message}");
    });
    // Without an `Option`, `neoc` sees the number, as for a single result.
    with_result(of(|| (1.0, usize::MAX)), &[], |returned| {
        // SAFETY: of the kinds of the function.
        let [_, large] = unsafe { items(returned) }.try_into().ok().unwrap();
        // SAFETY: a `usize`.
        assert_eq!(unsafe { large.unsigned }, u64::MAX);
    });
}

#[test]
fn texts_of_plain_data_can_be_borrowed_by_several_results() {
    fn both<'call>(one: &'call str, other: Option<&'call str>) -> (&'call str, &'call str) {
        (one, other.unwrap_or("none"))
    }
    let mut kept = KeptData::default();
    let plums = Data::from("plums");
    let other = plums.to_interface(&mut kept, 0).unwrap();
    let payloads = [
        Payload {
            text: List::new(b"pears"),
        },
        Payload {
            data: kept.pointer_to(other),
        },
    ];
    with_result(of(both), &payloads, |returned| {
        // SAFETY: two texts, before the result is freed.
        unsafe {
            let [one, other] = items(returned).try_into().ok().unwrap();
            assert_eq!((text_of(one), text_of(other)), ("pears", "plums"));
        }
    });
}

#[test]
fn either_keeps_kinds_that_plain_data_cannot_hold_if_they_are_alike() {
    let same = of(Either(
        |count: Option<u64>| (count, 1.0),
        |count: Option<u64>| (count, 2.0),
    ));
    let module = same.into_library();
    // SAFETY: the module is there forever.
    let (function, parameters) = unsafe {
        let function = &module.functions.items()[0];
        (function, function.parameters.items())
    };
    assert_eq!(parameters, [kind::OPTIONAL_U64]);
    assert_eq!(
        function.result,
        kind::several(&[kind::OPTIONAL_U64, kind::F64], false)
    );
}

#[test]
fn an_optional_integer_can_be_beside_an_object_that_is_taken() {
    struct Basket;
    impl ScriptObject for Basket {
        const NAME: &'static str = "Basket";
    }
    let module = of(|_: Object<Basket>, _: Option<u64>| {}).into_library();
    // SAFETY: the module is there forever.
    let parameters = unsafe { module.functions.items()[0].parameters.items() };
    assert_eq!(parameters, [kind::OBJECT_TO_TAKE, kind::OPTIONAL_U64]);
}

#[test]
fn an_entry_of_a_loop_has_three_values_at_most_and_the_first_is_there() {
    let several = |items: &[u32]| kind::several(items, false);
    assert!(kind::can_be_entry(several(&[
        kind::ITEM,
        kind::OPTIONAL_ITEM
    ])));
    assert!(kind::can_be_entry(several(&[
        kind::TEXT,
        kind::DATA,
        kind::OPTIONAL_U64
    ])));
    assert!(!kind::can_be_entry(several(&[
        kind::OPTIONAL_ITEM,
        kind::ITEM
    ])));
    assert!(!kind::can_be_entry(kind::several(&[kind::F64; 2], true)));
    // The lowest byte of these is how many they are, and not a kind.
    for count in 4..=8 {
        assert!(
            !kind::can_be_entry(several(&[kind::F64; 8][..count])),
            "{count}"
        );
    }
}

/// `neoc` has given it away before the library reads the other arguments, so nobody else would free it.
#[test]
fn an_object_to_take_is_dropped_if_there_is_no_memory_for_an_item() {
    static DROPPED: AtomicUsize = AtomicUsize::new(0);

    struct Crate;

    impl Drop for Crate {
        fn drop(&mut self) {
            DROPPED.fetch_add(1, SeqCst);
        }
    }

    impl ScriptObject for Crate {
        const NAME: &'static str = "Crate";
    }

    fn call<'call, A, F: Function<'call, A, ()>>(_: F, arguments: &[Payload]) -> Returned {
        let run = || {
            // SAFETY: the arguments are of these kinds, and stay until the call ends.
            unsafe { F::run(F::PARAMETERS, arguments.as_ptr()) }
        };
        catch_panic(run)
    }

    let data = interface::Data {
        kind: kind::TEXT,
        payload: Payload {
            text: List::new(b"pears"),
        },
    };
    let item = Payload {
        data: &raw const data,
    };
    let object = || Payload {
        object: Box::into_raw(Box::new(Crate)).cast(),
    };
    NO_ROOM.set(true);
    let after = call(|_: Item, _: Object<Crate>| {}, &[item, object()]);
    let before = call(|_: Object<Crate>, _: Key| {}, &[object(), item]);
    NO_ROOM.set(false);
    for returned in [after, before] {
        // SAFETY: a call has returned it.
        let problem = unsafe { read(&returned) }.unwrap_err();
        assert_eq!(problem, "not enough memory");
        // SAFETY: nothing uses it after this.
        unsafe { returned.free.map(|free| free(returned.owner)) };
    }
    assert_eq!(DROPPED.load(SeqCst), 2);
}
