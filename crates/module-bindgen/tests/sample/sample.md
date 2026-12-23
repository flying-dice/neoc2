# What scripts get of `sample`

| public items | offered | not yet | never |
|---|---|---|---|
| all | 44 | 90 | 12 |
| associated constant | 0 | 1 | 0 |
| associated type | 0 | 1 | 0 |
| constant | 0 | 1 | 0 |
| crate | 0 | 1 | 0 |
| enum | 0 | 3 | 0 |
| field | 0 | 5 | 0 |
| function | 26 | 52 | 9 |
| macro | 0 | 0 | 1 |
| module | 16 | 0 | 1 |
| primitive type | 1 | 0 | 0 |
| re-export | 0 | 1 | 0 |
| static | 0 | 1 | 1 |
| struct | 1 | 13 | 0 |
| trait | 0 | 1 | 0 |
| type alias | 0 | 4 | 0 |
| union | 0 | 1 | 0 |
| variant | 0 | 5 | 0 |

For 2 of the offered functions, rustc still has to say which types fit.
19 implementations of traits are not listed. What they give to a type is not available yet.

| never, because | items |
|---|---|
| it is not in stable Rust | 3 |
| its caller must name a Rust type | 3 |
| it is unsafe | 2 |
| it is a macro, which only Rust source can use | 1 |
| it needs a processor with special features | 1 |
| it uses a raw pointer, which only unsafe code can follow | 1 |
| its caller must choose a constant when it is compiled | 1 |

| not yet, because | items | for no other reason |
|---|---|---|
| it is or uses a Rust object | 34 | 33 |
| it fails with a type that does not always implement `Error` | 6 | 6 |
| it holds or returns a value of any type | 5 | 4 |
| it is or uses a trait | 5 | 5 |
| it takes or returns a function | 4 | 3 |
| it takes a text that must never go away (`&'static str`) | 4 | 4 |
| it is another name for a type | 4 | 4 |
| another item has the same path | 4 | 4 |
| it uses a generic type for one type of value, as in `Vec<u8>` | 3 | 2 |
| it uses a reference to a plain value, or one that can change it | 3 | 2 |
| it is a constant or a static | 3 | 3 |
| rustdoc's JSON, as it was given, says too little about it | 3 | 3 |
| it uses an `Option` | 2 | 1 |
| it uses a `bool` | 2 | 2 |
| it can take more than 8 arguments | 2 | 2 |
| it uses a type that depends on another one, as in `I::Item` | 1 | 0 |
| it uses a slice or an array | 1 | 1 |
| it uses a tuple | 1 | 1 |
| it uses a `Result` other than as its own result | 1 | 1 |
| it uses a `char` | 1 | 1 |
| it takes a `String` | 1 | 1 |
| it uses a path or another text of the system | 1 | 1 |
| it uses a float other than `f64` | 1 | 1 |
| it uses a 128-bit integer | 1 | 1 |
| it is async | 1 | 1 |

## Every public item

- module `sample`: offered
- enum `sample::Direction`: not available yet: it is or uses a Rust object
- variant `sample::Direction::Up`: not available yet: it is or uses a Rust object; also `sample::directions::Up`
- crate `sample::core`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `sample::directions`: offered
- function `sample::hidden_by_the_other`: offered as `() -> ()`
- function `sample::hidden_only_outside`: offered as `() -> ()`
- module `sample::inner`: offered; also `sample::inner::inner`
- function `sample::inner::hidden_only_outside`: offered as `() -> u32`
- module `sample::insides`: not available: it is not in stable Rust (`insides`); also `sample::whole_crate::insides`
- function `sample::insides::hidden_away`: not available: it is not in stable Rust (`insides`); also `sample::whole_crate::insides::hidden_away`
- module `sample::looks_back`: offered; also `sample::private_loop::looks_back`; also `sample::looks_back::private_loop::looks_back`
- module `sample::never`: offered
- static `sample::never::CHANGES`: not available: it is unsafe
- function `sample::never::names_a_constant`: not available: its caller must choose a constant when it is compiled
- function `sample::never::names_a_type`: not available: its caller must name a Rust type
- function `sample::never::names_a_type_in_a_bound`: not available: its caller must name a Rust type
- function `sample::never::names_whose_item`: not available: its caller must name a Rust type
- function `sample::never::pointer`: not available: it uses a raw pointer, which only unsafe code can follow
- function `sample::never::processor`: not available: it needs a processor with avx2
- function `sample::never::unsafe_function`: not available: it is unsafe
- module `sample::not_yet`: offered
- type alias `sample::not_yet::Alias`: not available yet: it is another name for a type
- struct `sample::not_yet::Around`: not available yet: it is or uses a Rust object
- constant `sample::not_yet::CONSTANT`: not available yet: it is a constant or a static
- enum `sample::not_yet::Choice`: not available yet: it is or uses a Rust object
- variant `sample::not_yet::Choice::Holds`: not available yet: it is or uses a Rust object
- field `sample::not_yet::Choice::Holds::0`: not available yet: it is or uses a Rust object
- variant `sample::not_yet::Choice::Names`: not available yet: it is or uses a Rust object
- field `sample::not_yet::Choice::Names::field`: not available yet: it is or uses a Rust object
- variant `sample::not_yet::Choice::Unit`: not available yet: it is or uses a Rust object
- struct `sample::not_yet::Defaulted`: not available yet: it is or uses a Rust object
- type alias `sample::not_yet::Eternal`: not available yet: it is another name for a type
- struct `sample::not_yet::Fixed`: not available yet: it is or uses a Rust object
- function `sample::not_yet::Fixed::count`: not available yet: it uses a generic type for one type of value, as in `Vec<u8>`
- struct `sample::not_yet::Generic`: not available yet: it is or uses a Rust object
- field `sample::not_yet::Generic::0`: not available yet: it is or uses a Rust object
- function `sample::not_yet::Generic::count`: not available yet: it holds or returns a value of any type
- struct `sample::not_yet::Grid`: not available yet: it is or uses a Rust object
- function `sample::not_yet::Grid::size`: not available yet: it uses a generic type for one type of value, as in `Vec<u8>`
- struct `sample::not_yet::Keeps`: not available yet: it is or uses a Rust object
- function `sample::not_yet::Keeps::length`: not available yet: it takes a text that must never go away (`&'static str`)
- struct `sample::not_yet::Object`: not available yet: it is or uses a Rust object
- function `sample::not_yet::Object::consumed`: not available yet: it is or uses a Rust object
- field `sample::not_yet::Object::field`: not available yet: it is or uses a Rust object
- struct `sample::not_yet::OnlyKind`: not available yet: it is or uses a Rust object
- function `sample::not_yet::OnlyKind::kind`: not available yet: it is or uses a Rust object
- union `sample::not_yet::Overlap`: not available yet: it is or uses a Rust object
- field `sample::not_yet::Overlap::whole`: not available yet: it is or uses a Rust object
- static `sample::not_yet::STATIC`: not available yet: it is a constant or a static
- trait `sample::not_yet::Trait`: not available yet: it is or uses a trait
- associated constant `sample::not_yet::Trait::CONSTANT`: not available yet: it is a constant or a static
- associated type `sample::not_yet::Trait::Type`: not available yet: it is or uses a trait
- function `sample::not_yet::Trait::method`: not available yet: it is or uses a trait
- function `sample::not_yet::any_number_of_arguments`: not available yet: it can take more than 8 arguments
- function `sample::not_yet::any_type_that_an_item_becomes`: not available yet: it holds or returns a value of any type
- function `sample::not_yet::any_type_that_fits`: not available yet: it holds or returns a value of any type
- function `sample::not_yet::any_value`: not available yet: it holds or returns a value of any type
- function `sample::not_yet::associated`: not available yet: it holds or returns a value of any type, and it uses a type that depends on another one, as in `I::Item`, and it uses an `Option`
- function `sample::not_yet::boolean`: not available yet: it uses a `bool`
- function `sample::not_yet::borrows_a_text_twice`: not available yet: it uses a reference to a plain value, or one that can change it
- function `sample::not_yet::callback`: not available yet: it takes or returns a function
- function `sample::not_yet::callback_in_place`: not available yet: it takes or returns a function
- function `sample::not_yet::callback_object`: not available yet: it takes or returns a function, and it uses a reference to a plain value, or one that can change it
- function `sample::not_yet::callback_pointer`: not available yet: it takes or returns a function
- function `sample::not_yet::changes_a_number`: not available yet: it uses a reference to a plain value, or one that can change it
- function `sample::not_yet::character`: not available yet: it uses a `char`
- function `sample::not_yet::error_by_default`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::fixed_generic`: not available yet: it is or uses a Rust object, and it uses a generic type for one type of value, as in `Vec<u8>`
- function `sample::not_yet::implementor`: not available yet: it is or uses a trait
- function `sample::not_yet::keeps_a_text`: not available yet: it takes a text that must never go away (`&'static str`)
- function `sample::not_yet::keeps_a_text_by_a_bound`: not available yet: it takes a text that must never go away (`&'static str`)
- function `sample::not_yet::keeps_a_text_through_an_alias`: not available yet: it takes a text that must never go away (`&'static str`)
- function `sample::not_yet::later`: not available yet: it is async
- function `sample::not_yet::many`: not available yet: it can take more than 8 arguments
- function `sample::not_yet::nested`: not available yet: it uses a `Result` other than as its own result
- function `sample::not_yet::number_as_error`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::object_as_error`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::object_with_a_kind_as_error`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::optional`: not available yet: it uses an `Option`
- function `sample::not_yet::owned`: not available yet: it takes a `String`
- function `sample::not_yet::paths`: not available yet: it uses a path or another text of the system
- module `sample::not_yet::shared`: offered
- function `sample::not_yet::shared`: not available yet: another item has the same path
- function `sample::not_yet::slice`: not available yet: it uses a slice or an array
- function `sample::not_yet::small`: not available yet: it uses a float other than `f64`
- function `sample::not_yet::sometimes_an_error`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::text_as_error`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::trait_object`: not available yet: it is or uses a trait
- function `sample::not_yet::tuple`: not available yet: it uses a tuple
- function `sample::not_yet::undescribed_error`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `sample::not_yet::wide`: not available yet: it uses a 128-bit integer
- macro `sample::nothing`: not available: it is a macro, which only Rust source can use
- module `sample::offered`: offered; also `sample::looks_back::offered`; also `sample::private_loop::looks_back::offered`
- struct `sample::offered::HTTPParseError`: not available yet: it is or uses a Rust object; also `sample::looks_back::offered::HTTPParseError`; also `sample::private_loop::looks_back::offered::HTTPParseError`
- struct `sample::offered::KindAsNumber`: not available yet: it is or uses a Rust object; also `sample::looks_back::offered::KindAsNumber`; also `sample::private_loop::looks_back::offered::KindAsNumber`
- function `sample::offered::KindAsNumber::kind`: not available yet: it is or uses a Rust object
- struct `sample::offered::KindAsText`: not available yet: it is or uses a Rust object; also `sample::looks_back::offered::KindAsText`; also `sample::private_loop::looks_back::offered::KindAsText`
- function `sample::offered::KindAsText::kind`: not available yet: it is or uses a Rust object
- type alias `sample::offered::Lent`: not available yet: it is another name for a type; also `sample::looks_back::offered::Lent`; also `sample::private_loop::looks_back::offered::Lent`
- struct `sample::offered::Unreadable`: not available yet: it is or uses a Rust object; also `sample::looks_back::offered::Unreadable`; also `sample::private_loop::looks_back::offered::Unreadable`
- struct `sample::offered::WithFunction`: offered; also `sample::looks_back::offered::WithFunction`; also `sample::private_loop::looks_back::offered::WithFunction`
- function `sample::offered::WithFunction::count`: offered as `() -> u32`
- function `sample::offered::WithFunction::method`: not available yet: it is or uses a Rust object
- function `sample::offered::borrows`: offered as `(&'a str, &str) -> &'a str`; also `sample::looks_back::offered::borrows`; also `sample::private_loop::looks_back::offered::borrows`
- function `sample::offered::borrows_from_nothing`: offered as `() -> &'a str`; also `sample::looks_back::offered::borrows_from_nothing`; also `sample::private_loop::looks_back::offered::borrows_from_nothing`
- function `sample::offered::borrows_through_an_alias`: offered as `(&'a str) -> &'a str`; also `sample::looks_back::offered::borrows_through_an_alias`; also `sample::private_loop::looks_back::offered::borrows_through_an_alias`
- function `sample::offered::constant`: offered as `() -> u32`; also `sample::looks_back::offered::constant`; also `sample::private_loop::looks_back::offered::constant`
- function `sample::offered::deprecated`: offered as `() -> ()`; also `sample::looks_back::offered::deprecated`; also `sample::private_loop::looks_back::offered::deprecated`
- function `sample::offered::ends`: offered as `() -> ()`; also `sample::looks_back::offered::ends`; also `sample::private_loop::looks_back::offered::ends`
- function `sample::offered::like_c`: offered as `(i32) -> i32`; also `sample::looks_back::offered::like_c`; also `sample::private_loop::looks_back::offered::like_c`
- function `sample::offered::nothing`: offered as `() -> ()`; also `sample::renamed::nought`; also `sample::looks_back::offered::nothing`; also `sample::private_loop::looks_back::offered::nothing`
- function `sample::offered::numbers`: offered as `(u8, u64, usize, f64) -> i64`; also `sample::looks_back::offered::numbers`; also `sample::private_loop::looks_back::offered::numbers`
- function `sample::offered::one_text_outlives_the_other`: offered as `(&'a str, &'b str) -> &'b str`; also `sample::looks_back::offered::one_text_outlives_the_other`; also `sample::private_loop::looks_back::offered::one_text_outlives_the_other`
- function `sample::offered::only_on_windows` (only on `windows`): offered as `() -> ()`; also `sample::looks_back::offered::only_on_windows` (only on `windows`); also `sample::private_loop::looks_back::offered::only_on_windows` (only on `windows`)
- function `sample::offered::open`: offered as `(P, P, Q, impl) -> ()`; also `sample::looks_back::offered::open`; also `sample::private_loop::looks_back::offered::open`
- function `sample::offered::text_for_ever`: offered as `(&str) -> &'static str`; also `sample::looks_back::offered::text_for_ever`; also `sample::private_loop::looks_back::offered::text_for_ever`
- function `sample::offered::ties_one_type_to_another`: offered as `(I) -> ()`; also `sample::looks_back::offered::ties_one_type_to_another`; also `sample::private_loop::looks_back::offered::ties_one_type_to_another`
- function `sample::offered::with_a_fixed_code`: offered as `(&str) -> u32, or the error 'http_parse_error'`; also `sample::looks_back::offered::with_a_fixed_code`; also `sample::private_loop::looks_back::offered::with_a_fixed_code`
- function `sample::offered::with_a_kind_as_text`: offered as `() -> (), or an error by its kind`; also `sample::looks_back::offered::with_a_kind_as_text`; also `sample::private_loop::looks_back::offered::with_a_kind_as_text`
- function `sample::offered::with_a_kind_that_is_no_name`: offered as `() -> (), or the error 'kind_as_number'`; also `sample::looks_back::offered::with_a_kind_that_is_no_name`; also `sample::private_loop::looks_back::offered::with_a_kind_that_is_no_name`
- function `sample::offered::with_a_kind_through_an_alias`: offered as `() -> (), or an error by its kind`; also `sample::looks_back::offered::with_a_kind_through_an_alias`; also `sample::private_loop::looks_back::offered::with_a_kind_through_an_alias`
- function `sample::offered::with_an_error_that_borrows`: offered as `(&str) -> &str, or the error 'unreadable'`; also `sample::looks_back::offered::with_an_error_that_borrows`; also `sample::private_loop::looks_back::offered::with_an_error_that_borrows`
- module `sample::primitive`: offered; also `sample::whole_crate::primitive`
- primitive type `sample::primitive::u32`: offered; also `sample::whole_crate::primitive::u32`
- function `sample::primitive::u32::doubled`: offered as `(u32) -> u32`
- module `sample::private_loop`: offered; also `sample::looks_back::private_loop`; also `sample::private_loop::looks_back::private_loop`
- function `sample::reachable`: offered as `() -> ()`
- module `sample::renamed`: offered
- re-export `sample::swap`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `sample::text`: offered; also `sample::whole_crate::text`
- function `sample::text::shout`: offered as `(&str) -> String`; also `sample::whole_crate::text::shout`
- function `sample::text::whisper`: not available: it is not in stable Rust (`whisper`); also `sample::whole_crate::text::whisper`
- module `sample::twice`: offered
- function `sample::twice::ambiguous`: not available yet: another item has the same path; also `sample::twice::first::ambiguous`
- function `sample::twice::ambiguous`: not available yet: another item has the same path; also `sample::twice::second::ambiguous`
- function `sample::twice::ambiguous_with_a_missing_one`: not available yet: another item has the same path; also `sample::twice::first::ambiguous_with_a_missing_one`
- function `sample::twice::ambiguous_with_a_missing_one`: not available yet: it uses a `bool`; also `sample::twice::second::ambiguous_with_a_missing_one`
- module `sample::twice::first`: offered
- module `sample::twice::second`: offered
- module `sample::whole_crate`: offered
- struct `sample::whole_crate::Failure`: not available yet: it is or uses a Rust object
- function `sample::whole_crate::Failure::kind`: not available yet: it is or uses a Rust object
- enum `sample::whole_crate::Kind`: not available yet: it is or uses a Rust object
- variant `sample::whole_crate::Kind::Broken`: not available yet: it is or uses a Rust object
- type alias `sample::whole_crate::Outcome`: not available yet: it is another name for a type
