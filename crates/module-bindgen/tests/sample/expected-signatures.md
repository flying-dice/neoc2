# What scripts get of `signatures`

| listed below | offered | not available yet | not available |
|---|---|---|---|
| all | 88 | 167 | 17 |
| associated constant | 0 | 2 | 0 |
| associated type | 0 | 1 | 0 |
| constant | 0 | 1 | 0 |
| enum | 1 | 2 | 0 |
| field | 0 | 9 | 0 |
| function | 57 | 108 | 15 |
| module | 25 | 0 | 0 |
| static | 0 | 1 | 2 |
| struct | 4 | 25 | 0 |
| trait | 0 | 3 | 0 |
| type alias | 0 | 10 | 0 |
| union | 1 | 1 | 0 |
| variant | 0 | 4 | 0 |

An item has one line for each different answer that its paths have. Paths that do not work are only listed if none does. Different items with the same path have a line each, even if the lines are the same.
Implementations of traits are not listed. What they give to a type is not available yet.
Not listed, because rustdoc does not tell about it: what is `#[doc(hidden)]`, methods in `impl dyn Trait`, and what a crate adds to slices, arrays, references and raw pointers of another one.

| not available, because | listed |
|---|---|
| rustc refuses it | 11 |
| it is unsafe | 3 |
| it needs a processor with special features | 1 |
| it takes a value of the type `!`, and there is none | 1 |
| it uses a raw pointer, which only unsafe code can follow | 1 |

| not available yet, because | listed | for no other reason |
|---|---|---|
| it is or uses a Rust object | 80 | 57 |
| it holds or returns a value of any type | 21 | 1 |
| it uses an `Option` | 14 | 2 |
| it takes or returns a function | 12 | 6 |
| it uses a reference to a plain value, or one that can change it | 12 | 4 |
| it uses a `bool` | 12 | 4 |
| it fails with a type that does not always implement `Error` | 12 | 5 |
| it is or uses a trait | 11 | 9 |
| it is another name for a type | 10 | 10 |
| it uses a tuple | 6 | 4 |
| rustdoc's JSON, as it was given, says too little about it | 5 | 4 |
| it is a constant or a static | 4 | 4 |
| its caller chooses a type, and rustc refuses the call with `f64` as well as with `&str` | 4 | 3 |
| it uses a type that depends on another one, as in `I::Item` | 3 | 1 |
| it uses a slice or an array | 3 | 1 |
| it is async | 3 | 2 |
| it can take more than 8 arguments | 2 | 2 |
| it uses a `Result` other than as its own result | 1 | 1 |
| it uses a `char` | 1 | 1 |
| it takes a `String` | 1 | 1 |
| it uses a path or another text of the system | 1 | 1 |
| it uses a float other than `f64` | 1 | 1 |
| it uses a 128-bit integer | 1 | 1 |
| another item has the same path | 1 | 1 |

## Every public item

- module `signatures`: offered
- module `signatures::chosen`: offered
- struct `signatures::chosen::Holder`: offered
- function `signatures::chosen::Holder::look_at`: offered as `(f64) -> ()` or `(&str) -> ()`
- function `signatures::chosen::a_duration_fits`: offered as `() -> ()`
- function `signatures::chosen::and_a_bool`: not available yet: it holds or returns a value of any type, and it uses a reference to a plain value, or one that can change it, and it uses a `bool`
- function `signatures::chosen::and_keeps_a_text`: not available yet: its caller chooses a type, and rustc refuses the call with `f64` as well as with `&str`
- function `signatures::chosen::any_text_behind_a_reference`: offered as `(&str) -> ()`
- function `signatures::chosen::as_an_error`: not available yet: it fails with a type that does not always implement `Error`
- function `signatures::chosen::behind_a_reference`: not available yet: it holds or returns a value of any type, and it uses a reference to a plain value, or one that can change it
- function `signatures::chosen::both`: offered as `(f64) -> ()` or `(&str) -> ()`
- function `signatures::chosen::error_that_is_none`: not available yet: it fails with a type that does not always implement `Error`
- function `signatures::chosen::in_an_object`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type
- function `signatures::chosen::in_an_option`: not available yet: it uses a slice or an array, and it uses a tuple, and it uses an `Option`
- function `signatures::chosen::none`: not available yet: its caller chooses a type, and rustc refuses the call with `f64` as well as with `&str`
- function `signatures::chosen::number`: offered as `(f64) -> f64`
- function `signatures::chosen::one_of_each`: offered as `(f64, &str) -> ()`
- function `signatures::chosen::requires_static_type`: offered as `(f64) -> ()`
- function `signatures::chosen::text`: offered as `(&str) -> ()`
- function `signatures::chosen::text_behind_a_reference`: offered as `(&str) -> usize`
- function `signatures::chosen::times`: not available yet: its caller chooses a type, and rustc refuses the call with `f64` as well as with `&str`
- function `signatures::chosen::twice`: offered as `(f64, f64) -> f64` or `(&str, &str) -> &str`
- function `signatures::chosen::two`: offered as `(f64, f64) -> f64, or the error 'http_parse_error'` or `(&str, f64) -> &str, or the error 'http_parse_error'` or `(f64, &str) -> f64, or the error 'http_parse_error'` or `(&str, &str) -> &str, or the error 'http_parse_error'`
- module `signatures::errors`: offered
- struct `signatures::errors::HTTPParseError`: not available yet: it is or uses a Rust object
- struct `signatures::errors::HTTP_Error`: not available yet: it is or uses a Rust object
- trait `signatures::errors::HasKind`: not available yet: it is or uses a trait
- function `signatures::errors::HasKind::kind`: not available yet: it is or uses a trait
- struct `signatures::errors::KindAsNumber`: not available yet: it is or uses a Rust object
- function `signatures::errors::KindAsNumber::kind`: not available yet: it is or uses a Rust object
- struct `signatures::errors::KindAsObject`: not available yet: it is or uses a Rust object
- function `signatures::errors::KindAsObject::kind`: not available yet: it is or uses a Rust object
- struct `signatures::errors::KindAsText`: not available yet: it is or uses a Rust object
- function `signatures::errors::KindAsText::kind`: not available yet: it is or uses a Rust object
- struct `signatures::errors::KindForOne`: not available yet: it is or uses a Rust object
- field `signatures::errors::KindForOne::0`: not available yet: it is or uses a Rust object
- function `signatures::errors::KindForOne::kind`: not available yet: it is or uses a Rust object
- struct `signatures::errors::KindOfABox`: not available yet: it is or uses a Rust object
- function `signatures::errors::KindOfABox::kind`: not available yet: it is or uses a Rust object
- struct `signatures::errors::KindOfItsOwn`: not available yet: it is or uses a Rust object
- struct `signatures::errors::KindOfMore`: not available yet: it is or uses a Rust object
- function `signatures::errors::KindOfMore::kind`: not available yet: it is or uses a Rust object
- struct `signatures::errors::KindOfTrait`: not available yet: it is or uses a Rust object
- struct `signatures::errors::KindOrNone`: not available yet: it is or uses a Rust object
- function `signatures::errors::KindOrNone::kind`: not available yet: it is or uses a Rust object, and it uses an `Option`
- struct `signatures::errors::KindThatChanges`: not available yet: it is or uses a Rust object
- function `signatures::errors::KindThatChanges::kind`: not available yet: it is or uses a Rust object
- struct `signatures::errors::KindWithWords`: not available yet: it is or uses a Rust object
- function `signatures::errors::KindWithWords::kind`: not available yet: it is or uses a Rust object
- struct `signatures::errors::KindWithoutDebug`: not available yet: it is or uses a Rust object
- function `signatures::errors::KindWithoutDebug::kind`: not available yet: it is or uses a Rust object
- type alias `signatures::errors::Outcome`: not available yet: it is another name for a type
- struct `signatures::errors::Unprintable`: not available yet: it is or uses a Rust object
- enum `signatures::errors::Words`: not available yet: it is or uses a Rust object
- variant `signatures::errors::Words::Broken`: not available yet: it is or uses a Rust object
- function `signatures::errors::borrowed`: offered as `() -> (), or the error 'http_parse_error'`
- function `signatures::errors::default_of_an_alias`: offered as `() -> u32, or the error 'http_parse_error'`
- function `signatures::errors::kind_as_number`: offered as `() -> (), or an error by its kind, else 'kind_as_number'`
- function `signatures::errors::kind_as_object`: offered as `() -> (), or an error by its kind, else 'kind_as_object'`
- function `signatures::errors::kind_as_text`: offered as `() -> (), or an error by its kind, else 'kind_as_text'`
- function `signatures::errors::kind_for_another_type`: offered as `() -> (), or the error 'kind_for_one'`
- function `signatures::errors::kind_of_a_box`: offered as `() -> (), or the error 'kind_of_a_box'`
- function `signatures::errors::kind_of_a_trait`: offered as `() -> (), or the error 'kind_of_trait'`
- function `signatures::errors::kind_of_an_undescribed_type`: offered as `() -> (), or an error by its kind, else 'error'`
- function `signatures::errors::kind_of_another_crate`: offered as `() -> (), or an error by its kind, else 'failure'`
- function `signatures::errors::kind_that_can_be_missing`: offered as `() -> (), or an error by its kind, else 'kind_or_none'`
- function `signatures::errors::kind_that_changes_it`: offered as `() -> (), or an error by its kind, else 'kind_that_changes'`
- function `signatures::errors::kind_that_is_private`: offered as `() -> (), or the error 'kind_of_its_own'`
- function `signatures::errors::kind_that_needs_more`: offered as `() -> (), or the error 'kind_of_more'`
- function `signatures::errors::kind_that_nothing_prints`: offered as `() -> (), or the error 'kind_without_debug'`
- function `signatures::errors::kind_with_words_of_its_own`: offered as `() -> (), or an error by its kind, else 'kind_with_words'`
- function `signatures::errors::name_of_the_type`: offered as `(&str) -> u32, or the error 'http_parse_error'`
- function `signatures::errors::name_with_a_line`: offered as `() -> (), or the error 'http_error'`
- function `signatures::errors::never`: offered as `() -> u32, or the error 'never'`
- function `signatures::errors::only_fails`: offered as `() -> (), or the error 'http_parse_error'`
- module `signatures::never`: offered
- static `signatures::never::CHANGES`: not available: it is unsafe
- static `signatures::never::UNKNOWN`: not available: it is unsafe
- function `signatures::never::no_value`: not available: it takes a value of the type `!`, and there is none
- function `signatures::never::pointer`: not available: it uses a raw pointer, which only unsafe code can follow
- function `signatures::never::processor`: not available: it needs a processor with aes, sm4
- function `signatures::never::unsafe_function`: not available: it is unsafe
- module `signatures::not_yet`: offered
- type alias `signatures::not_yet::Alias`: not available yet: it is another name for a type
- constant `signatures::not_yet::CONSTANT`: not available yet: it is a constant or a static
- enum `signatures::not_yet::Choice`: not available yet: it is or uses a Rust object
- variant `signatures::not_yet::Choice::Holds`: not available yet: it is or uses a Rust object
- field `signatures::not_yet::Choice::Holds::0`: not available yet: it is or uses a Rust object
- variant `signatures::not_yet::Choice::Names`: not available yet: it is or uses a Rust object
- field `signatures::not_yet::Choice::Names::field`: not available yet: it is or uses a Rust object
- variant `signatures::not_yet::Choice::Unit`: not available yet: it is or uses a Rust object
- type alias `signatures::not_yet::Deep`: not available yet: it is another name for a type
- struct `signatures::not_yet::Grid`: not available yet: it is or uses a Rust object
- struct `signatures::not_yet::NothingIn`: not available yet: it is or uses a Rust object
- struct `signatures::not_yet::Object`: not available yet: it is or uses a Rust object
- function `signatures::not_yet::Object::consumed`: not available yet: it is or uses a Rust object
- field `signatures::not_yet::Object::field`: not available yet: it is or uses a Rust object
- type alias `signatures::not_yet::Often`: not available yet: it is another name for a type
- type alias `signatures::not_yet::OptionalRow`: not available yet: it is another name for a type
- union `signatures::not_yet::Overlap`: not available yet: it is or uses a Rust object
- field `signatures::not_yet::Overlap::whole`: not available yet: it is or uses a Rust object
- struct `signatures::not_yet::Page`: not available yet: it is or uses a Rust object
- associated constant `signatures::not_yet::Page::FOR_16_BITS`: not available yet: it is a constant or a static
- static `signatures::not_yet::STATIC`: not available yet: it is a constant or a static
- trait `signatures::not_yet::Trait`: not available yet: it is or uses a trait
- associated constant `signatures::not_yet::Trait::CONSTANT`: not available yet: it is a constant or a static
- associated type `signatures::not_yet::Trait::Type`: not available yet: it is or uses a trait
- function `signatures::not_yet::Trait::method`: not available yet: it is or uses a trait
- type alias `signatures::not_yet::Twice`: not available yet: it is another name for a type
- function `signatures::not_yet::alias_with_a_number`: not available yet: it uses a slice or an array, and it uses an `Option`, and it uses a `bool`
- function `signatures::not_yet::any_error`: not available yet: it holds or returns a value of any type
- function `signatures::not_yet::any_number_of_arguments`: not available yet: it can take more than 8 arguments
- function `signatures::not_yet::any_value`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type
- function `signatures::not_yet::any_value_as_result`: not available yet: it holds or returns a value of any type, and it uses an `Option`
- function `signatures::not_yet::any_value_deep_in_an_object`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type
- function `signatures::not_yet::any_value_to_change`: not available yet: it holds or returns a value of any type, and it uses a reference to a plain value, or one that can change it
- function `signatures::not_yet::associated`: not available yet: it uses a type that depends on another one, as in `I::Item`, and it uses an `Option`
- function `signatures::not_yet::associated_error`: not available yet: it uses a type that depends on another one, as in `I::Item`
- function `signatures::not_yet::associated_in_an_object`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type, and it uses a type that depends on another one, as in `I::Item`, and it uses a reference to a plain value, or one that can change it
- function `signatures::not_yet::big`: not available yet: it uses a tuple
- function `signatures::not_yet::boolean`: not available yet: it uses a `bool`
- function `signatures::not_yet::borrows_a_text_twice`: not available yet: it uses a reference to a plain value, or one that can change it
- function `signatures::not_yet::borrows_an_owned_text`: not available yet: it uses a reference to a plain value, or one that can change it
- function `signatures::not_yet::callback`: not available yet: it takes or returns a function
- function `signatures::not_yet::callback_after_where`: not available yet: it takes or returns a function
- function `signatures::not_yet::callback_in_a_box`: not available yet: it is or uses a Rust object, and it takes or returns a function
- function `signatures::not_yet::callback_in_place`: not available yet: it takes or returns a function
- function `signatures::not_yet::callback_object`: not available yet: it takes or returns a function, and it uses a reference to a plain value, or one that can change it
- function `signatures::not_yet::callback_pointer`: not available yet: it takes or returns a function
- function `signatures::not_yet::changes_a_number`: not available yet: it uses a reference to a plain value, or one that can change it
- function `signatures::not_yet::changes_a_text`: not available yet: it uses a reference to a plain value, or one that can change it
- function `signatures::not_yet::character`: not available yet: it uses a `char`
- function `signatures::not_yet::chosen_error`: not available yet: it uses a `bool`
- function `signatures::not_yet::chosen_error_in_place`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type, and it uses a reference to a plain value, or one that can change it, and it uses a `bool`
- function `signatures::not_yet::deep`: not available yet: it is or uses a Rust object
- function `signatures::not_yet::error_of_a_choice`: not available yet: it uses a `bool`
- function `signatures::not_yet::flag_of_a_number`: not available yet: it holds or returns a value of any type, and it uses a reference to a plain value, or one that can change it, and it uses a `bool`
- function `signatures::not_yet::flag_of_a_text`: not available yet: it uses a `bool`
- function `signatures::not_yet::generic_with_a_number`: not available yet: it is or uses a Rust object
- function `signatures::not_yet::implementor`: not available yet: it is or uses a trait
- function `signatures::not_yet::implementors_in_an_object`: not available yet: it is or uses a Rust object, and it is or uses a trait
- function `signatures::not_yet::later`: not available yet: it is async
- function `signatures::not_yet::many`: not available yet: it can take more than 8 arguments
- function `signatures::not_yet::nested`: not available yet: it uses a `Result` other than as its own result
- function `signatures::not_yet::nothing_as_error`: not available yet: it fails with a type that does not always implement `Error`
- function `signatures::not_yet::number_as_error`: not available yet: it fails with a type that does not always implement `Error`
- function `signatures::not_yet::number_of_a_text_later`: not available yet: it is async
- function `signatures::not_yet::object_as_error`: not available yet: it fails with a type that does not always implement `Error`
- function `signatures::not_yet::object_as_error_for_a_text`: not available yet: it is or uses a Rust object, and it fails with a type that does not always implement `Error`
- function `signatures::not_yet::object_as_error_for_all`: not available yet: it uses a `bool`, and it fails with a type that does not always implement `Error`
- function `signatures::not_yet::object_as_error_for_texts`: not available yet: it fails with a type that does not always implement `Error`, and its caller chooses a type, and rustc refuses the call with `f64` as well as with `&str`
- function `signatures::not_yet::object_as_error_later`: not available yet: it uses a `bool`, and it fails with a type that does not always implement `Error`, and it is async
- function `signatures::not_yet::object_as_error_of_a_flag`: not available yet: it uses a `bool`, and it fails with a type that does not always implement `Error`
- function `signatures::not_yet::of_fixed_types`: not available yet: it is or uses a Rust object
- function `signatures::not_yet::option_to_change`: not available yet: it uses a reference to a plain value, or one that can change it, and it uses an `Option`
- function `signatures::not_yet::optional`: not available yet: it uses an `Option`
- function `signatures::not_yet::optional_and_never_there`: not available yet: it uses an `Option`
- function `signatures::not_yet::owned`: not available yet: it takes a `String`
- function `signatures::not_yet::paths`: not available yet: it uses a path or another text of the system
- function `signatures::not_yet::private_type`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `signatures::not_yet::shared`: offered
- function `signatures::not_yet::shared`: not available yet: another item has the same path
- function `signatures::not_yet::slice`: not available yet: it uses a slice or an array
- function `signatures::not_yet::small`: not available yet: it uses a float other than `f64`
- function `signatures::not_yet::some_error`: not available yet: it is or uses a trait
- function `signatures::not_yet::text_as_error`: not available yet: it uses a `bool`, and it fails with a type that does not always implement `Error`
- function `signatures::not_yet::too_big`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `signatures::not_yet::trait_object`: not available yet: it is or uses a trait
- function `signatures::not_yet::trait_object_in_an_object`: not available yet: it is or uses a Rust object, and it is or uses a trait
- function `signatures::not_yet::tuple`: not available yet: it uses a tuple
- function `signatures::not_yet::tuple_as_error`: not available yet: it uses a tuple, and it fails with a type that does not always implement `Error`
- function `signatures::not_yet::undescribed_error`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `signatures::not_yet::undescribed_in_an_object`: not available yet: it is or uses a Rust object, and rustdoc's JSON, as it was given, says too little about it
- function `signatures::not_yet::undescribed_result`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `signatures::not_yet::wide`: not available yet: it uses a 128-bit integer
- module `signatures::offered`: offered
- enum `signatures::offered::EnumWithFunction`: offered
- function `signatures::offered::EnumWithFunction::count`: offered as `() -> u32`
- struct `signatures::offered::Fixed`: offered
- function `signatures::offered::Fixed::count`: offered as `() -> u32`
- type alias `signatures::offered::Lent`: not available yet: it is another name for a type
- union `signatures::offered::UnionWithFunction`: offered
- function `signatures::offered::UnionWithFunction::count`: offered as `() -> u32`
- field `signatures::offered::UnionWithFunction::whole`: not available yet: it is or uses a Rust object
- struct `signatures::offered::WithField`: offered
- field `signatures::offered::WithField::count`: not available yet: it is or uses a Rust object
- function `signatures::offered::WithField::count`: offered as `() -> u32`
- struct `signatures::offered::WithFunction`: offered
- function `signatures::offered::WithFunction::count`: offered as `() -> u32`
- function `signatures::offered::WithFunction::method`: not available yet: it is or uses a Rust object
- function `signatures::offered::borrows`: offered as `(&str, &str) -> &str`
- function `signatures::offered::ends`: offered as `() -> ()`
- function `signatures::offered::like_c`: offered as `(i32) -> i32`
- module `signatures::offered::names`: offered
- function `signatures::offered::names::end`: offered as `() -> ()`, which a script writes as `["end"]`
- function `signatures::offered::names::grüße`: offered as `() -> ()`, which a script writes as `["grüße"]`
- function `signatures::offered::names::loop`: offered as `() -> ()`
- module `signatures::offered::names::type`: offered
- function `signatures::offered::names::type::plain`: offered as `() -> ()`
- function `signatures::offered::nothing`: offered as `() -> ()`
- function `signatures::offered::numbers`: offered as `(u8, u64, usize, f64) -> i64`
- function `signatures::offered::text_for_ever`: offered as `() -> &str`
- function `signatures::offered::text_through_an_alias`: offered as `(&str) -> String`
- module `signatures::refused`: offered
- struct `signatures::refused::Picky`: not available yet: it is or uses a Rust object
- function `signatures::refused::Picky::needs_a_rare_number`: not available: rustc refuses it: the associated function or constant `needs_a_rare_number` exists for struct `Picky<'_>`, but its trait bounds were not satisfied
- function `signatures::refused::Picky::needs_every_text`: not available: rustc refuses it: no associated function or constant named `needs_every_text` found for struct `Picky<'_>` in the current scope
- struct `signatures::refused::PickyTwice`: not available yet: it is or uses a Rust object
- function `signatures::refused::PickyTwice::needs_every_text`: not available: rustc refuses it: no associated function or constant named `needs_every_text` found for struct `PickyTwice<'_, _>` in the current scope
- function `signatures::refused::PickyTwice::needs_every_text`: not available: rustc refuses it: no associated function or constant named `needs_every_text` found for struct `PickyTwice<'_, _>` in the current scope
- trait `signatures::refused::Rare`: not available yet: it is or uses a trait
- struct `signatures::refused::Sized`: not available yet: it is or uses a Rust object
- function `signatures::refused::Sized::size`: not available: rustc refuses it: type annotations needed
- struct `signatures::refused::Two`: not available yet: it is or uses a Rust object
- function `signatures::refused::Two::count`: not available: rustc refuses it: multiple applicable items in scope
- function `signatures::refused::Two::count`: not available: rustc refuses it: multiple applicable items in scope
- function `signatures::refused::keeps_a_text`: not available: rustc refuses it: borrowed data escapes outside of function
- function `signatures::refused::names_a_type`: not available: rustc refuses it: type annotations needed
- function `signatures::refused::never_holds`: not available: rustc refuses it: the trait bound `for<'x> BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, &'x str>>>>>>>>>: Copy` is not satisfied
- function `signatures::refused::with_a_wrong_error_too`: not available: rustc refuses it: the trait bound `&u8: Rare` is not satisfied
- module `signatures::written_in_two_ways`: offered
- struct `signatures::written_in_two_ways::Holder`: not available yet: it is or uses a Rust object
- field `signatures::written_in_two_ways::Holder::0`: not available yet: it is or uses a Rust object
- function `signatures::written_in_two_ways::Holder::as_itself`: not available yet: it is or uses a Rust object, and it takes or returns a function
- function `signatures::written_in_two_ways::Holder::by_its_name`: not available yet: it is or uses a Rust object, and it takes or returns a function
- module `signatures::written_in_two_ways::alias`: offered
- type alias `signatures::written_in_two_ways::alias::Names`: not available yet: it is another name for a type
- function `signatures::written_in_two_ways::alias::by_its_name`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type, and it uses an `Option`
- function `signatures::written_in_two_ways::alias::written_out`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type, and it uses an `Option`
- module `signatures::written_in_two_ways::any_value`: offered
- function `signatures::written_in_two_ways::any_value::named`: offered as `(f64) -> ()` or `(&str) -> ()`
- function `signatures::written_in_two_ways::any_value::unnamed`: offered as `(f64) -> ()` or `(&str) -> ()`
- module `signatures::written_in_two_ways::any_value_behind_a_reference`: offered
- function `signatures::written_in_two_ways::any_value_behind_a_reference::named`: offered as `(&str) -> ()`
- function `signatures::written_in_two_ways::any_value_behind_a_reference::unnamed`: offered as `(&str) -> ()`
- module `signatures::written_in_two_ways::any_value_deep_inside`: offered
- function `signatures::written_in_two_ways::any_value_deep_inside::named`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type, and it uses an `Option`
- function `signatures::written_in_two_ways::any_value_deep_inside::unnamed`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type, and it uses an `Option`
- module `signatures::written_in_two_ways::any_value_in_an_object`: offered
- function `signatures::written_in_two_ways::any_value_in_an_object::named`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type
- function `signatures::written_in_two_ways::any_value_in_an_object::unnamed`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type
- module `signatures::written_in_two_ways::any_value_in_an_option`: offered
- function `signatures::written_in_two_ways::any_value_in_an_option::named`: not available yet: it holds or returns a value of any type, and it uses an `Option`
- function `signatures::written_in_two_ways::any_value_in_an_option::unnamed`: not available yet: it holds or returns a value of any type, and it uses an `Option`
- module `signatures::written_in_two_ways::bound`: offered
- function `signatures::written_in_two_ways::bound::after_where`: offered as `(f64) -> ()`
- function `signatures::written_in_two_ways::bound::at_the_name`: offered as `(f64) -> ()`
- module `signatures::written_in_two_ways::callback`: offered
- function `signatures::written_in_two_ways::callback::named`: not available yet: it takes or returns a function
- function `signatures::written_in_two_ways::callback::unnamed`: not available yet: it takes or returns a function
- module `signatures::written_in_two_ways::callback_in_an_object`: offered
- function `signatures::written_in_two_ways::callback_in_an_object::after_where`: not available yet: it is or uses a Rust object, and it takes or returns a function
- function `signatures::written_in_two_ways::callback_in_an_object::unnamed`: not available yet: it is or uses a Rust object, and it takes or returns a function
- module `signatures::written_in_two_ways::default_of_an_object`: offered
- function `signatures::written_in_two_ways::default_of_an_object::left_out`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type
- function `signatures::written_in_two_ways::default_of_an_object::written_out`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type
- module `signatures::written_in_two_ways::lifetime_of_an_object`: offered
- struct `signatures::written_in_two_ways::lifetime_of_an_object::Line`: not available yet: it is or uses a Rust object
- field `signatures::written_in_two_ways::lifetime_of_an_object::Line::0`: not available yet: it is or uses a Rust object
- function `signatures::written_in_two_ways::lifetime_of_an_object::left_out`: not available yet: it is or uses a Rust object
- function `signatures::written_in_two_ways::lifetime_of_an_object::written_out`: not available yet: it is or uses a Rust object
- module `signatures::written_in_two_ways::many_parts`: offered
- type alias `signatures::written_in_two_ways::many_parts::Same`: not available yet: it is another name for a type
- function `signatures::written_in_two_ways::many_parts::by_itself`: not available yet: it uses a tuple
- function `signatures::written_in_two_ways::many_parts::through_an_alias`: not available yet: it uses a tuple
- module `signatures::written_in_two_ways::names_in_another_order`: offered
- function `signatures::written_in_two_ways::names_in_another_order::backwards`: offered as `(f64, f64) -> ()` or `(&str, f64) -> ()` or `(f64, &str) -> ()` or `(&str, &str) -> ()`
- function `signatures::written_in_two_ways::names_in_another_order::forwards`: offered as `(f64, f64) -> ()` or `(&str, f64) -> ()` or `(f64, &str) -> ()` or `(&str, &str) -> ()`
- module `signatures::written_in_two_ways::result_of_an_alias`: offered
- type alias `signatures::written_in_two_ways::result_of_an_alias::Outcome`: not available yet: it is another name for a type
- function `signatures::written_in_two_ways::result_of_an_alias::by_its_name`: offered as `() -> u32, or the error 'http_parse_error'`
- function `signatures::written_in_two_ways::result_of_an_alias::written_out`: offered as `() -> u32, or the error 'http_parse_error'`
