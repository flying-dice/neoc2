//! Calls the functions through their `extern "C"` form, as `neoc` does.

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use super::{Either, Function, into_data};
use crate::{
    Data, Module, ScriptObject,
    data::KeptData,
    interface::{self, List, Payload, Returned, kind},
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
