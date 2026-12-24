use std::{fmt, io};

use crate::{
    coded::{Coded, snake_case},
    plan::{Answer, Item, Offer},
};

#[test]
fn a_code_is_the_name_of_the_kind() {
    #[derive(Debug)]
    enum Kind {
        BadPear,
        _Unnamed,
        WithNumber(#[expect(dead_code)] u32),
        WithField {
            #[expect(dead_code)]
            field: u32,
        },
    }

    let kinds: [&dyn fmt::Debug; 5] = [
        &Kind::BadPear,
        &Kind::_Unnamed,
        &"BadPear",
        &Kind::WithNumber(3),
        &Kind::WithField { field: 3 },
    ];
    let codes = kinds.map(|kind| Coded::of_kind(String::new(), kind, "other").code);
    let expected = [
        "bad_pear",
        "_unnamed",
        "bad_pear",
        "with_number",
        "with_field",
    ];
    assert_eq!(codes, expected);
}

#[test]
fn what_is_no_name_is_no_code() {
    let kinds: [&dyn fmt::Debug; 8] = [
        &404,
        &"_",
        &"not today",
        &"",
        &None::<u32>,
        &Some("Pear"),
        &true,
        &["Pear"],
    ];
    for kind in kinds {
        assert_eq!(
            Coded::of_kind(String::new(), kind, "other").code,
            "other",
            "{kind:?}"
        );
    }
}

#[test]
fn an_error_keeps_its_message() {
    let error = Coded::new(&io::Error::other("no pears"), "error");
    assert_eq!((&*error.code, &*error.to_string()), ("error", "no pears"));
}

#[test]
fn a_type_gives_a_code() {
    let names = [
        "ParseFloatError",
        "IOError",
        "HTTP_Error",
        "Utf8Error",
        "error",
    ];
    let codes = [
        "parse_float_error",
        "io_error",
        "http_error",
        "utf8_error",
        "error",
    ];
    assert_eq!(names.map(snake_case), codes);
}

#[test]
fn luau_takes_some_names_after_a_dot() {
    let is_luau_name = |path: &str| {
        let item = Item {
            path: path.to_owned(),
            kind: "field",
            answer: Answer::Offered(Offer::Table),
        };
        item.is_luau_name()
    };
    assert!(
        ["shop::price", "shop::_2", "r#type"]
            .into_iter()
            .all(is_luau_name)
    );
    assert!(
        !["Pair::0", "shop::end", "shop::größe"]
            .into_iter()
            .any(is_luau_name)
    );
}
