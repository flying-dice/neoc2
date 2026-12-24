# What scripts get of `sample`

| listed below | offered | not available yet | not available |
|---|---|---|---|
| all | 204 | 241 | 44 |
| associated constant | 0 | 5 | 0 |
| associated type | 0 | 3 | 0 |
| constant | 0 | 2 | 0 |
| crate | 0 | 2 | 0 |
| enum | 1 | 7 | 0 |
| field | 0 | 22 | 0 |
| function | 111 | 124 | 31 |
| macro | 0 | 0 | 1 |
| module | 82 | 3 | 5 |
| primitive type | 2 | 0 | 0 |
| re-export | 0 | 10 | 3 |
| static | 0 | 1 | 2 |
| struct | 7 | 34 | 2 |
| trait | 0 | 4 | 0 |
| type alias | 0 | 11 | 0 |
| union | 1 | 2 | 0 |
| variant | 0 | 11 | 0 |

An item has one line for each different answer that its paths have. Paths that do not work are only listed if none does. Different items with the same path have a line each, even if the lines are the same.
Implementations of traits are not listed. What they give to a type is not available yet.
Not listed, because rustdoc does not tell about it: what is `#[doc(hidden)]`, methods in `impl dyn Trait`, and what a crate adds to slices, arrays, references and raw pointers of another one.

| not available, because | listed |
|---|---|
| rustc refuses it | 18 |
| it is not in stable Rust | 15 |
| it is unsafe | 6 |
| it is a macro, which only Rust source can use | 2 |
| it needs a processor with special features | 1 |
| it takes a value of the type `!`, and there is none | 1 |
| it uses a raw pointer, which only unsafe code can follow | 1 |

| not available yet, because | listed | for no other reason |
|---|---|---|
| it is or uses a Rust object | 116 | 85 |
| the compiled crate does not have it, as on another system or without a feature | 23 | 8 |
| it holds or returns a value of any type | 22 | 1 |
| rustdoc's JSON, as it was given, says too little about it | 18 | 17 |
| it is or uses a trait | 16 | 12 |
| it uses an `Option` | 16 | 2 |
| it takes or returns a function | 14 | 6 |
| it uses a reference to a plain value, or one that can change it | 11 | 4 |
| it is another name for a type | 11 | 11 |
| another item has the same path | 11 | 11 |
| it uses a `bool` | 9 | 1 |
| it is a constant or a static | 8 | 5 |
| it fails with a type that does not always implement `Error` | 8 | 5 |
| it uses a tuple | 6 | 4 |
| it uses a slice or an array | 4 | 1 |
| it uses a type that depends on another one, as in `I::Item` | 3 | 1 |
| its caller chooses a type, and rustc refuses the call with `f64` as well as with `&str` | 3 | 3 |
| it can take more than 8 arguments | 2 | 2 |
| it uses a `Result` other than as its own result | 1 | 1 |
| it uses a `char` | 1 | 1 |
| it takes a `String` | 1 | 1 |
| it uses a path or another text of the system | 1 | 1 |
| it uses a float other than `f64` | 1 | 1 |
| it uses a 128-bit integer | 1 | 1 |
| it is async | 1 | 1 |

## Every public item

- primitive type `array`: offered
- function `array::length_of_an_array`: not available yet: it holds or returns a value of any type, and it uses a slice or an array
- function `array::length_of_every_array`: not available: rustc refuses it: cannot find module or crate `array` in this scope
- module `sample`: offered; also `sample::itself`
- enum `sample::Direction`: not available yet: it is or uses a Rust object
- variant `sample::Direction::Up`: not available yet: it is or uses a Rust object; also `sample::directions::Up`
- field `sample::Direction::Up::steps`: not available yet: it is or uses a Rust object
- module `sample::chosen`: offered
- struct `sample::chosen::Holder`: offered
- function `sample::chosen::Holder::look_at`: offered as `(f64) -> ()` or `(&str) -> ()`
- function `sample::chosen::a_duration_fits`: offered as `() -> ()`
- function `sample::chosen::and_a_bool`: not available yet: it holds or returns a value of any type, and it uses a reference to a plain value, or one that can change it, and it uses a `bool`
- function `sample::chosen::and_keeps_a_text`: not available yet: its caller chooses a type, and rustc refuses the call with `f64` as well as with `&str`
- function `sample::chosen::any_text_behind_a_reference`: offered as `(&str) -> ()`
- function `sample::chosen::as_an_error`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::chosen::behind_a_reference`: not available yet: it holds or returns a value of any type, and it uses a reference to a plain value, or one that can change it
- function `sample::chosen::both`: offered as `(f64) -> ()` or `(&str) -> ()`
- function `sample::chosen::error_that_is_none`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::chosen::in_an_object`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type
- function `sample::chosen::in_an_option`: not available yet: it uses a slice or an array, and it uses a tuple, and it uses an `Option`
- function `sample::chosen::none`: not available yet: its caller chooses a type, and rustc refuses the call with `f64` as well as with `&str`
- function `sample::chosen::number`: offered as `(f64) -> f64`
- function `sample::chosen::one_of_each`: offered as `(f64, &str) -> ()`
- function `sample::chosen::requires_static_type`: offered as `(f64) -> ()`
- function `sample::chosen::text`: offered as `(&str) -> ()`
- function `sample::chosen::text_behind_a_reference`: offered as `(&str) -> usize`
- function `sample::chosen::times`: not available yet: its caller chooses a type, and rustc refuses the call with `f64` as well as with `&str`
- function `sample::chosen::twice`: offered as `(f64, f64) -> f64` or `(&str, &str) -> &str`
- function `sample::chosen::two`: offered as `(f64, f64) -> f64, or the error 'http_parse_error'` or `(&str, f64) -> &str, or the error 'http_parse_error'` or `(f64, &str) -> f64, or the error 'http_parse_error'` or `(&str, &str) -> &str, or the error 'http_parse_error'`
- module `sample::condition_of_the_item`: offered
- function `sample::condition_of_the_item::function` (only on `windows`): offered as `() -> ()`, which a script writes as `["function"]`
- crate `sample::core`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `sample::directions`: offered
- module `sample::either_way`: offered
- function `sample::either_way::same` (only on `windows`): offered as `() -> ()`
- module `sample::errors`: offered
- struct `sample::errors::HTTPParseError`: not available yet: it is or uses a Rust object
- trait `sample::errors::HasKind`: not available yet: it is or uses a trait
- function `sample::errors::HasKind::kind`: not available yet: it is or uses a trait
- struct `sample::errors::KindAsNumber`: not available yet: it is or uses a Rust object
- function `sample::errors::KindAsNumber::kind`: not available yet: it is or uses a Rust object
- struct `sample::errors::KindAsObject`: not available yet: it is or uses a Rust object
- function `sample::errors::KindAsObject::kind`: not available yet: it is or uses a Rust object
- struct `sample::errors::KindAsText`: not available yet: it is or uses a Rust object
- function `sample::errors::KindAsText::kind`: not available yet: it is or uses a Rust object
- struct `sample::errors::KindForOne`: not available yet: it is or uses a Rust object
- field `sample::errors::KindForOne::0`: not available yet: it is or uses a Rust object
- function `sample::errors::KindForOne::kind`: not available yet: it is or uses a Rust object
- struct `sample::errors::KindOfABox`: not available yet: it is or uses a Rust object
- function `sample::errors::KindOfABox::kind`: not available yet: it is or uses a Rust object
- struct `sample::errors::KindOfItsOwn`: not available yet: it is or uses a Rust object
- struct `sample::errors::KindOfMore`: not available yet: it is or uses a Rust object
- function `sample::errors::KindOfMore::kind`: not available yet: it is or uses a Rust object
- struct `sample::errors::KindOfTrait`: not available yet: it is or uses a Rust object
- struct `sample::errors::KindOrNone`: not available yet: it is or uses a Rust object
- function `sample::errors::KindOrNone::kind`: not available yet: it is or uses a Rust object, and it uses an `Option`
- struct `sample::errors::KindThatChanges`: not available yet: it is or uses a Rust object
- function `sample::errors::KindThatChanges::kind`: not available yet: it is or uses a Rust object
- struct `sample::errors::KindWithWords`: not available yet: it is or uses a Rust object
- function `sample::errors::KindWithWords::kind`: not available yet: it is or uses a Rust object
- struct `sample::errors::KindWithoutDebug`: not available yet: it is or uses a Rust object
- function `sample::errors::KindWithoutDebug::kind`: not available yet: it is or uses a Rust object
- type alias `sample::errors::Outcome`: not available yet: it is another name for a type
- struct `sample::errors::Unprintable`: not available yet: it is or uses a Rust object
- enum `sample::errors::Words`: not available yet: it is or uses a Rust object
- variant `sample::errors::Words::Broken`: not available yet: it is or uses a Rust object
- function `sample::errors::borrowed`: offered as `() -> (), or the error 'http_parse_error'`
- function `sample::errors::default_of_an_alias`: offered as `() -> u32, or the error 'http_parse_error'`
- function `sample::errors::kind_as_number`: offered as `() -> (), or an error by its kind, else 'kind_as_number'`
- function `sample::errors::kind_as_object`: offered as `() -> (), or an error by its kind, else 'kind_as_object'`
- function `sample::errors::kind_as_text`: offered as `() -> (), or an error by its kind, else 'kind_as_text'`
- function `sample::errors::kind_for_another_type`: offered as `() -> (), or the error 'kind_for_one'`
- function `sample::errors::kind_of_a_box`: offered as `() -> (), or the error 'kind_of_a_box'`
- function `sample::errors::kind_of_a_trait`: offered as `() -> (), or the error 'kind_of_trait'`
- function `sample::errors::kind_of_an_undescribed_type`: offered as `() -> (), or an error by its kind, else 'error'`
- function `sample::errors::kind_of_another_crate`: offered as `() -> (), or an error by its kind, else 'failure'`
- function `sample::errors::kind_that_can_be_missing`: offered as `() -> (), or an error by its kind, else 'kind_or_none'`
- function `sample::errors::kind_that_changes_it`: offered as `() -> (), or an error by its kind, else 'kind_that_changes'`
- function `sample::errors::kind_that_is_private`: offered as `() -> (), or the error 'kind_of_its_own'`
- function `sample::errors::kind_that_needs_more`: offered as `() -> (), or the error 'kind_of_more'`
- function `sample::errors::kind_that_nothing_prints`: offered as `() -> (), or the error 'kind_without_debug'`
- function `sample::errors::kind_with_words_of_its_own`: offered as `() -> (), or an error by its kind, else 'kind_with_words'`
- function `sample::errors::name_of_the_type`: offered as `(&str) -> u32, or the error 'http_parse_error'`
- function `sample::errors::never`: offered as `() -> u32, or the error 'never'`
- function `sample::errors::only_fails`: offered as `() -> (), or the error 'http_parse_error'`
- module `sample::features`: offered
- struct `sample::features::Always`: offered
- associated constant `sample::features::Always::IS_OFF`: not available yet: it is a constant or a static, and the compiled crate does not have it, as on another system or without a feature
- function `sample::features::Always::is_off`: not available yet: the compiled crate does not have it, as on another system or without a feature
- function `sample::features::Always::is_off_and_a_method`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- function `sample::features::Always::is_on` (only on `feature = "on"` and `windows`): offered as `() -> ()`
- trait `sample::features::AlwaysATrait`: not available yet: it is or uses a trait
- associated constant `sample::features::AlwaysATrait::IS_OFF`: not available yet: it is a constant or a static, and the compiled crate does not have it, as on another system or without a feature
- associated constant `sample::features::AlwaysATrait::IS_ON`: not available yet: it is a constant or a static
- associated type `sample::features::AlwaysATrait::IsOff`: not available yet: it is or uses a trait, and the compiled crate does not have it, as on another system or without a feature
- associated type `sample::features::AlwaysATrait::IsOn`: not available yet: it is or uses a trait
- function `sample::features::AlwaysATrait::is_off`: not available yet: it is or uses a trait, and the compiled crate does not have it, as on another system or without a feature
- function `sample::features::AlwaysATrait::is_on`: not available yet: it is or uses a trait
- enum `sample::features::EnumOrFunction`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- function `sample::features::EnumOrFunction`: offered as `() -> ()`
- enum `sample::features::InAVariant`: not available yet: it is or uses a Rust object
- variant `sample::features::InAVariant::Fields`: not available yet: it is or uses a Rust object
- field `sample::features::InAVariant::Fields::is_off`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- field `sample::features::InAVariant::Fields::is_on`: not available yet: it is or uses a Rust object
- variant `sample::features::InAVariant::IsOff`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- field `sample::features::InAVariant::IsOff::inside`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- union `sample::features::OneField`: not available yet: it is or uses a Rust object
- field `sample::features::OneField::is_off`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- field `sample::features::OneField::is_on`: not available yet: it is or uses a Rust object
- struct `sample::features::TypeOrFunction`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- function `sample::features::TypeOrFunction`: offered as `() -> ()`
- struct `sample::features::WithFields`: not available yet: it is or uses a Rust object
- field `sample::features::WithFields::is_off`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- field `sample::features::WithFields::is_on`: not available yet: it is or uses a Rust object
- struct `sample::features::WithNumbers`: not available yet: it is or uses a Rust object
- field `sample::features::WithNumbers::0`: not available yet: it is or uses a Rust object
- field `sample::features::WithNumbers::1`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- function `sample::features::condition_that_rustc_cannot_read` (only on `1.0.0`): offered as `() -> ()`
- function `sample::features::is_off` (only on `feature = "off"`): not available yet: the compiled crate does not have it, as on another system or without a feature
- function `sample::features::is_on` (only on `feature = "on"`): offered as `() -> ()`
- module `sample::features::module_or_constant`: offered
- constant `sample::features::module_or_constant`: not available yet: it is a constant or a static, and the compiled crate does not have it, as on another system or without a feature
- module `sample::features::module_or_function`: not available yet: the compiled crate does not have it, as on another system or without a feature
- function `sample::features::module_or_function`: offered as `() -> ()`
- function `sample::features::module_or_function::inside`: not available yet: the compiled crate does not have it, as on another system or without a feature
- module `sample::features::module_that_is_off`: not available yet: the compiled crate does not have it, as on another system or without a feature
- struct `sample::features::module_that_is_off::Object`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- function `sample::features::module_that_is_off::inside`: not available yet: the compiled crate does not have it, as on another system or without a feature
- function `sample::features::module_that_is_off::unsafe_function`: not available: it is unsafe
- module `sample::features::name`: offered
- function `sample::features::name`: not available yet: the compiled crate does not have it, as on another system or without a feature
- module `sample::function_and_table`: offered
- struct `sample::function_and_table::Type`: not available yet: it is or uses a Rust object
- function `sample::function_and_table::Type`: not available yet: another item has the same path
- field `sample::function_and_table::Type::value`: not available yet: it is or uses a Rust object
- module `sample::function_and_table::functions`: offered
- function `sample::function_and_table::functions::Type`: offered as `() -> ()`
- function `sample::function_and_table::functions::name`: offered as `() -> ()`
- module `sample::function_and_table::name`: offered
- function `sample::function_and_table::name`: not available yet: another item has the same path
- function `sample::function_and_table::name::inside`: offered as `() -> ()`
- module `sample::glob_back`: offered
- function `sample::glob_back::around`: offered as `() -> ()`; also `sample::glob_back::inner::around`
- module `sample::glob_back::inner`: offered; also `sample::glob_back::inner::inner`
- function `sample::glob_back::inside`: offered as `() -> ()`; also `sample::glob_back::inner::inside`
- module `sample::hidden_by_constructors`: offered
- variant `sample::hidden_by_constructors::Circle`: not available yet: it is or uses a Rust object; also `sample::hidden_by_constructors::Shape::Circle`
- variant `sample::hidden_by_constructors::Cube`: not available yet: it is or uses a Rust object; also `sample::hidden_by_constructors::Shape::Cube`
- function `sample::hidden_by_constructors::Cube`: not available yet: another item has the same path
- enum `sample::hidden_by_constructors::Shape`: not available yet: it is or uses a Rust object
- variant `sample::hidden_by_constructors::Square`: not available yet: it is or uses a Rust object; also `sample::hidden_by_constructors::Shape::Square`
- field `sample::hidden_by_constructors::Square::0`: not available yet: it is or uses a Rust object
- struct `sample::hidden_by_constructors::Unfinished`: not available yet: it is or uses a Rust object; also `sample::text::Unfinished`
- function `sample::hidden_by_constructors::Unfinished`: not available yet: another item has the same path
- struct `sample::hidden_by_constructors::Voice`: not available yet: it is or uses a Rust object; also `sample::text::Voice`
- function `sample::hidden_by_constructors::Voice`: not available yet: another item has the same path
- function `sample::hidden_by_constructors::Voice::is_low`: not available: it is not in stable Rust (`whisper`)
- function `sample::hidden_by_constructors::Voice::is_low`: not available: it is not in stable Rust (`whisper`)
- struct `sample::hidden_by_constructors::braces`: not available yet: it is or uses a Rust object
- function `sample::hidden_by_constructors::braces`: not available yet: another item has the same path
- module `sample::hidden_by_constructors::functions`: offered
- function `sample::hidden_by_constructors::functions::Circle`: offered as `() -> ()`
- function `sample::hidden_by_constructors::functions::Cube`: offered as `() -> ()`
- function `sample::hidden_by_constructors::functions::Square`: offered as `() -> ()`
- function `sample::hidden_by_constructors::functions::Unfinished`: offered as `() -> ()`
- function `sample::hidden_by_constructors::functions::Voice`: offered as `() -> ()`
- function `sample::hidden_by_constructors::functions::braces`: offered as `() -> ()`
- function `sample::hidden_by_constructors::functions::tuple`: offered as `() -> ()`
- function `sample::hidden_by_constructors::functions::unit`: offered as `() -> ()`
- struct `sample::hidden_by_constructors::tuple`: not available yet: it is or uses a Rust object
- field `sample::hidden_by_constructors::tuple::0`: not available yet: it is or uses a Rust object
- struct `sample::hidden_by_constructors::unit`: not available yet: it is or uses a Rust object
- module `sample::hidden_by_private`: offered
- module `sample::hidden_by_private::functions`: offered
- module `sample::hidden_by_private::functions::only_a_module`: offered
- function `sample::hidden_by_private::functions::only_a_module`: not available yet: another item has the same path
- function `sample::hidden_by_private::functions::private`: offered as `() -> ()`
- function `sample::hidden_by_private::functions::private_use`: offered as `() -> ()`
- function `sample::hidden_by_private::only_a_module`: offered as `() -> ()`
- module `sample::hidden_by_public`: offered
- module `sample::hidden_by_public::functions`: offered
- function `sample::hidden_by_public::functions::name`: offered as `() -> ()`
- function `sample::hidden_by_public::name`: offered as `() -> ()`
- function `sample::hidden_by_the_other`: offered as `() -> ()`
- module `sample::insides`: not available: it is not in stable Rust (`insides`); also `sample::whole_crate::insides`
- function `sample::insides::generic_let_through`: not available: it is unsafe
- function `sample::insides::hidden_away`: not available: it is not in stable Rust (`insides`)
- function `sample::insides::let_through`: not available: it is unsafe
- module `sample::late_way`: offered
- function `sample::late_way::same`: offered as `() -> ()`
- module `sample::like_a_method`: offered
- function `sample::like_a_method::count`: offered as `(u32) -> ()`; also `sample::whole_crate::bool::count`
- module `sample::looks_back`: offered; also `sample::private_loop::looks_back`
- module `sample::nameless`: offered
- module `sample::never`: offered
- static `sample::never::CHANGES`: not available: it is unsafe
- static `sample::never::UNKNOWN`: not available: it is unsafe
- function `sample::never::no_value`: not available: it takes a value of the type `!`, and there is none
- function `sample::never::pointer`: not available: it uses a raw pointer, which only unsafe code can follow
- function `sample::never::processor`: not available: it needs a processor with aes, sm4
- function `sample::never::unsafe_function`: not available: it is unsafe
- module `sample::not_yet`: offered
- type alias `sample::not_yet::Alias`: not available yet: it is another name for a type
- constant `sample::not_yet::CONSTANT`: not available yet: it is a constant or a static
- enum `sample::not_yet::Choice`: not available yet: it is or uses a Rust object
- variant `sample::not_yet::Choice::Holds`: not available yet: it is or uses a Rust object
- field `sample::not_yet::Choice::Holds::0`: not available yet: it is or uses a Rust object
- variant `sample::not_yet::Choice::Names`: not available yet: it is or uses a Rust object
- field `sample::not_yet::Choice::Names::field`: not available yet: it is or uses a Rust object
- variant `sample::not_yet::Choice::Unit`: not available yet: it is or uses a Rust object
- type alias `sample::not_yet::Deep`: not available yet: it is another name for a type
- struct `sample::not_yet::Grid`: not available yet: it is or uses a Rust object
- struct `sample::not_yet::Object`: not available yet: it is or uses a Rust object
- function `sample::not_yet::Object::consumed`: not available yet: it is or uses a Rust object
- field `sample::not_yet::Object::field`: not available yet: it is or uses a Rust object
- type alias `sample::not_yet::Often`: not available yet: it is another name for a type
- type alias `sample::not_yet::OptionalRow`: not available yet: it is another name for a type
- union `sample::not_yet::Overlap`: not available yet: it is or uses a Rust object
- field `sample::not_yet::Overlap::whole`: not available yet: it is or uses a Rust object
- struct `sample::not_yet::Page`: not available yet: it is or uses a Rust object
- associated constant `sample::not_yet::Page::FOR_16_BITS`: not available yet: it is a constant or a static
- static `sample::not_yet::STATIC`: not available yet: it is a constant or a static
- trait `sample::not_yet::Trait`: not available yet: it is or uses a trait
- associated constant `sample::not_yet::Trait::CONSTANT`: not available yet: it is a constant or a static
- associated type `sample::not_yet::Trait::Type`: not available yet: it is or uses a trait
- function `sample::not_yet::Trait::method`: not available yet: it is or uses a trait
- type alias `sample::not_yet::Twice`: not available yet: it is another name for a type
- function `sample::not_yet::alias_with_a_number`: not available yet: it uses a slice or an array, and it uses an `Option`, and it uses a `bool`
- function `sample::not_yet::any_error`: not available yet: it holds or returns a value of any type
- function `sample::not_yet::any_number_of_arguments`: not available yet: it can take more than 8 arguments
- function `sample::not_yet::any_value`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type
- function `sample::not_yet::any_value_as_result`: not available yet: it holds or returns a value of any type, and it uses an `Option`
- function `sample::not_yet::any_value_deep_in_an_object`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type
- function `sample::not_yet::any_value_to_change`: not available yet: it holds or returns a value of any type, and it uses a reference to a plain value, or one that can change it
- function `sample::not_yet::associated`: not available yet: it uses a type that depends on another one, as in `I::Item`, and it uses an `Option`
- function `sample::not_yet::associated_error`: not available yet: it uses a type that depends on another one, as in `I::Item`
- function `sample::not_yet::associated_in_an_object`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type, and it uses a type that depends on another one, as in `I::Item`, and it uses a reference to a plain value, or one that can change it
- function `sample::not_yet::big`: not available yet: it uses a tuple
- function `sample::not_yet::boolean`: not available yet: it uses a `bool`
- function `sample::not_yet::borrows_a_text_twice`: not available yet: it uses a reference to a plain value, or one that can change it
- function `sample::not_yet::borrows_an_owned_text`: not available yet: it uses a reference to a plain value, or one that can change it
- function `sample::not_yet::callback`: not available yet: it takes or returns a function
- function `sample::not_yet::callback_after_where`: not available yet: it takes or returns a function
- function `sample::not_yet::callback_in_a_box`: not available yet: it is or uses a Rust object, and it takes or returns a function
- function `sample::not_yet::callback_in_place`: not available yet: it takes or returns a function
- function `sample::not_yet::callback_object`: not available yet: it takes or returns a function, and it uses a reference to a plain value, or one that can change it
- function `sample::not_yet::callback_pointer`: not available yet: it takes or returns a function
- function `sample::not_yet::changes_a_number`: not available yet: it uses a reference to a plain value, or one that can change it
- function `sample::not_yet::changes_a_text`: not available yet: it uses a reference to a plain value, or one that can change it
- function `sample::not_yet::character`: not available yet: it uses a `char`
- function `sample::not_yet::deep`: not available yet: it is or uses a Rust object
- function `sample::not_yet::generic_with_a_number`: not available yet: it is or uses a Rust object
- function `sample::not_yet::implementor`: not available yet: it is or uses a trait
- function `sample::not_yet::implementors_in_an_object`: not available yet: it is or uses a Rust object, and it is or uses a trait
- function `sample::not_yet::later`: not available yet: it is async
- function `sample::not_yet::many`: not available yet: it can take more than 8 arguments
- function `sample::not_yet::nested`: not available yet: it uses a `Result` other than as its own result
- function `sample::not_yet::nothing_as_error`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::number_as_error`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::object_as_error`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::of_fixed_types`: not available yet: it is or uses a Rust object
- function `sample::not_yet::option_to_change`: not available yet: it uses a reference to a plain value, or one that can change it, and it uses an `Option`
- function `sample::not_yet::optional`: not available yet: it uses an `Option`
- function `sample::not_yet::optional_and_never_there`: not available yet: it uses an `Option`
- function `sample::not_yet::owned`: not available yet: it takes a `String`
- function `sample::not_yet::paths`: not available yet: it uses a path or another text of the system
- function `sample::not_yet::private_type`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `sample::not_yet::shared`: offered
- function `sample::not_yet::shared`: not available yet: another item has the same path
- function `sample::not_yet::slice`: not available yet: it uses a slice or an array
- function `sample::not_yet::small`: not available yet: it uses a float other than `f64`
- function `sample::not_yet::some_error`: not available yet: it is or uses a trait
- function `sample::not_yet::text_as_error`: not available yet: it uses a `bool`, and it fails with a type that does not always implement `Error`
- function `sample::not_yet::too_big`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `sample::not_yet::trait_object`: not available yet: it is or uses a trait
- function `sample::not_yet::trait_object_in_an_object`: not available yet: it is or uses a Rust object, and it is or uses a trait
- function `sample::not_yet::tuple`: not available yet: it uses a tuple
- function `sample::not_yet::tuple_as_error`: not available yet: it uses a tuple, and it fails with a type that does not always implement `Error`
- function `sample::not_yet::undescribed_error`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `sample::not_yet::undescribed_in_an_object`: not available yet: it is or uses a Rust object, and rustdoc's JSON, as it was given, says too little about it
- function `sample::not_yet::undescribed_result`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `sample::not_yet::wide`: not available yet: it uses a 128-bit integer
- macro `sample::nothing`: not available: it is a macro, which only Rust source can use
- module `sample::offered`: offered
- enum `sample::offered::EnumWithFunction`: offered
- function `sample::offered::EnumWithFunction::count`: offered as `() -> u32`
- struct `sample::offered::Fixed`: offered
- function `sample::offered::Fixed::count`: offered as `() -> u32`
- type alias `sample::offered::Lent`: not available yet: it is another name for a type
- union `sample::offered::UnionWithFunction`: offered
- function `sample::offered::UnionWithFunction::count`: offered as `() -> u32`
- field `sample::offered::UnionWithFunction::whole`: not available yet: it is or uses a Rust object
- struct `sample::offered::WithField`: offered
- field `sample::offered::WithField::count`: not available yet: it is or uses a Rust object
- function `sample::offered::WithField::count`: offered as `() -> u32`
- struct `sample::offered::WithFunction`: offered
- function `sample::offered::WithFunction::count`: offered as `() -> u32`
- function `sample::offered::WithFunction::method`: not available yet: it is or uses a Rust object
- function `sample::offered::borrows`: offered as `(&str, &str) -> &str`
- function `sample::offered::ends`: offered as `() -> ()`
- function `sample::offered::like_c`: offered as `(i32) -> i32`
- module `sample::offered::names`: offered
- function `sample::offered::names::end`: offered as `() -> ()`, which a script writes as `["end"]`
- function `sample::offered::names::grüße`: offered as `() -> ()`, which a script writes as `["grüße"]`
- function `sample::offered::names::loop`: offered as `() -> ()`
- module `sample::offered::names::type`: offered
- function `sample::offered::names::type::plain`: offered as `() -> ()`
- function `sample::offered::nothing`: offered as `() -> ()`; also `sample::renamed::end`, which a script writes as `["end"]`; also `sample::renamed::nought`
- function `sample::offered::numbers`: offered as `(u8, u64, usize, f64) -> i64`
- function `sample::offered::text_for_ever`: offered as `() -> &str`
- function `sample::offered::text_through_an_alias`: offered as `(&str) -> String`
- module `sample::one_item_twice`: offered
- module `sample::one_item_twice::first`: offered
- function `sample::one_item_twice::same`: offered as `() -> ()`; also `sample::one_item_twice::first::same`; also `sample::one_item_twice::second::same`
- module `sample::one_item_twice::second`: offered
- module `sample::primitive`: offered; also `sample::whole_crate::primitive`
- primitive type `sample::primitive::bool`: offered; also `sample::renamed_primitives::flag`
- function `sample::primitive::bool::count`: offered as `() -> u32`
- function `sample::primitive::bool::count_below`: offered as `() -> u32`
- function `sample::primitive::bool::ok_or`: not available yet: it uses a `bool`, and it fails with a type that does not always implement `Error`
- function `sample::primitive::bool::ok_or_else`: not available yet: it holds or returns a value of any type, and it takes or returns a function, and it uses a `bool`
- function `sample::primitive::bool::then`: not available yet: it holds or returns a value of any type, and it takes or returns a function, and it uses an `Option`, and it uses a `bool`
- function `sample::primitive::bool::then_some`: not available yet: it uses an `Option`, and it uses a `bool`
- function `sample::primitive::bool::toggle`: not available yet: it uses a reference to a plain value, or one that can change it, and it uses a `bool`
- module `sample::private_loop`: offered; also `sample::looks_back::private_loop`
- function `sample::reachable`: offered as `() -> ()`
- module `sample::refused`: offered
- struct `sample::refused::Picky`: not available yet: it is or uses a Rust object
- function `sample::refused::Picky::needs_a_rare_number`: not available: rustc refuses it: the associated function or constant `needs_a_rare_number` exists for struct `Picky<'_>`, but its trait bounds were not satisfied
- function `sample::refused::Picky::needs_every_text`: not available: rustc refuses it: no associated function or constant named `needs_every_text` found for struct `Picky<'_>` in the current scope
- struct `sample::refused::PickyTwice`: not available yet: it is or uses a Rust object
- function `sample::refused::PickyTwice::needs_every_text`: not available: rustc refuses it: no associated function or constant named `needs_every_text` found for struct `PickyTwice<'_, _>` in the current scope
- function `sample::refused::PickyTwice::needs_every_text`: not available: rustc refuses it: no associated function or constant named `needs_every_text` found for struct `PickyTwice<'_, _>` in the current scope
- trait `sample::refused::Rare`: not available yet: it is or uses a trait
- struct `sample::refused::Sized`: not available yet: it is or uses a Rust object
- function `sample::refused::Sized::size`: not available: rustc refuses it: type annotations needed
- struct `sample::refused::Two`: not available yet: it is or uses a Rust object
- function `sample::refused::Two::count`: not available: rustc refuses it: multiple applicable items in scope
- function `sample::refused::Two::count`: not available: rustc refuses it: multiple applicable items in scope
- function `sample::refused::keeps_a_text`: not available: rustc refuses it: borrowed data escapes outside of function
- function `sample::refused::names_a_type`: not available: rustc refuses it: type annotations needed
- function `sample::refused::never_holds`: not available: rustc refuses it: the trait bound `for<'x> BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, &'x str>>>>>>>>>: Copy` is not satisfied
- function `sample::refused::with_a_wrong_error_too`: not available: rustc refuses it: the trait bound `&u8: Rare` is not satisfied
- module `sample::refused_twice`: offered
- module `sample::refused_twice::by_another_name`: offered
- function `sample::refused_twice::by_another_name::one`: offered as `() -> ()`
- function `sample::refused_twice::by_another_name::other`: not available: rustc refuses it: `other` is ambiguous
- module `sample::refused_twice::by_its_name`: offered
- function `sample::refused_twice::by_its_name::one`: not available: rustc refuses it: `one` is ambiguous
- function `sample::refused_twice::by_its_name::other`: offered as `() -> ()`
- module `sample::renamed`: offered
- module `sample::renamed::other_crate`: offered
- module `sample::renamed_primitives`: offered
- re-export `sample::renamed_primitives::not_bool`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `sample::stability`: offered; also `sample::whole_crate::stability`
- struct `sample::stability::Cursor`: offered
- function `sample::stability::Cursor::as_unstable_as_the_block`: not available: it is not in stable Rust (`insides`)
- function `sample::stability::Cursor::count`: offered as `() -> u32`
- function `sample::stability::Cursor::method`: not available yet: it is or uses a Rust object
- function `sample::stability::Cursor::method_as_unstable_as_the_block`: not available: it is not in stable Rust (`insides`)
- module `sample::stability::area`: not available: it is not in stable Rust (`insides`)
- function `sample::stability::area`: offered as `() -> ()`
- function `sample::stability::arrives`: offered as `() -> ()`
- function `sample::stability::nowhere`: not available: it is not in stable Rust (`insides`)
- function `sample::stability::nowhere_either`: not available yet: the compiled crate does not have it, as on another system or without a feature
- module `sample::stability::one`: not available: it is not in stable Rust (`one`)
- struct `sample::stability::one::Object`: not available: it is not in stable Rust (`one`)
- function `sample::stability::one::function`: not available: it is not in stable Rust (`one`)
- function `sample::stability::renamed`: offered as `(&str) -> String`; also `sample::text::shout`
- module `sample::stability::two`: not available: it is not in stable Rust (`two`)
- struct `sample::stability::two::Object`: not available: it is not in stable Rust (`two`)
- function `sample::stability::two::function`: not available: it is not in stable Rust (`two`)
- re-export `sample::swap`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `sample::text`: offered; also `sample::whole_crate::text`
- function `sample::text::whisper`: not available: it is not in stable Rust (`whisper`)
- module `sample::twice`: offered
- module `sample::twice::first`: offered
- function `sample::twice::first::function`: offered as `() -> ()`, which a script writes as `["function"]`
- module `sample::twice::first::module`: offered
- function `sample::twice::first::module::in_first`: offered as `() -> ()`
- module `sample::twice::renamed`: offered; also `sample::twice::second::module`; also `sample::twice::second::renamed`
- function `sample::twice::renamed::in_second`: offered as `() -> ()`
- module `sample::twice::second`: offered
- function `sample::twice::second::function`: offered as `() -> ()`, which a script writes as `["function"]`
- module `sample::twice_in_one_namespace`: offered
- struct `sample::twice_in_one_namespace::Shape`: offered
- function `sample::twice_in_one_namespace::Shape`: not available: rustc refuses it: `Shape` is ambiguous
- function `sample::twice_in_one_namespace::Shape::count`: offered as `() -> u32`
- re-export `sample::twice_in_one_namespace::also_a_macro`: not available: rustc refuses it: `also_a_macro` is ambiguous
- re-export `sample::twice_in_one_namespace::also_a_macro`: not available: rustc refuses it: `also_a_macro` is ambiguous
- function `sample::twice_in_one_namespace::also_a_macro`: offered as `() -> ()`
- module `sample::twice_in_one_namespace::name`: not available: rustc refuses it: `name` is ambiguous
- function `sample::twice_in_one_namespace::name`: offered as `() -> ()`
- module `sample::two_names`: offered
- module `sample::two_names::a`: offered; also `sample::two_names::b`; also `sample::two_names::longer::module`
- function `sample::two_names::a::inside`: offered as `() -> ()`
- module `sample::two_names::longer`: offered
- module `sample::unresolved`: offered
- module `sample::unresolved::glob`: offered
- re-export `sample::unresolved::glob::*`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `sample::unresolved::glob::local`: offered, which a script writes as `["local"]`
- function `sample::unresolved::glob::local::align_of`: offered as `() -> ()`
- function `sample::unresolved::glob::other`: offered as `() -> ()`; also `sample::unresolved::glob::local::other`
- module `sample::unresolved::name`: offered
- re-export `sample::unresolved::name::fs`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `sample::unresolved::name::fs`: not available yet: another item has the same path
- module `sample::unresolved::name::local`: offered, which a script writes as `["local"]`
- function `sample::unresolved::name::local::fs`: offered as `() -> ()`
- function `sample::unresolved::name::local::swap`: offered as `() -> ()`
- re-export `sample::unresolved::name::swap`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `sample::unresolved::of_any_kind`: offered
- module `sample::unresolved::of_any_kind::local`: offered, which a script writes as `["local"]`
- module `sample::unresolved::of_any_kind::name`: offered; also `sample::unresolved::of_any_kind::local::name`
- re-export `sample::unresolved::of_any_kind::name`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `sample::unresolved::of_any_kind::name::inside`: offered as `() -> ()`
- module `sample::unresolved::of_the_same_name`: offered
- re-export `sample::unresolved::of_the_same_name::Type`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `sample::unresolved::of_the_same_name::Type`: not available yet: another item has the same path
- module `sample::unresolved::of_the_same_name::local`: offered, which a script writes as `["local"]`
- function `sample::unresolved::of_the_same_name::local::Type`: offered as `() -> ()`
- function `sample::unresolved::of_the_same_name::local::name`: offered as `() -> ()`
- re-export `sample::unresolved::of_the_same_name::name`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `sample::unresolved::of_the_same_name::name`: not available yet: another item has the same path
- re-export `sample::unresolved::println`: not available: it is a macro, which only Rust source can use
- module `sample::unresolved::without_contents`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `sample::versions`: offered
- function `sample::versions::capacity`: offered as `() -> u32`; also `sample::renamed::other_crate::capacity`
- re-export `sample::versions::new_price`: not available yet: rustdoc's JSON, as it was given, says too little about it
- re-export `sample::versions::old_price`: not available yet: rustdoc's JSON, as it was given, says too little about it
- crate `sample::versions::old_version`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `sample::whole_crate`: offered; also `sample::renamed::used_crate`
- struct `sample::whole_crate::Failure`: not available yet: it is or uses a Rust object
- function `sample::whole_crate::Failure::kind`: not available yet: it is or uses a Rust object
- enum `sample::whole_crate::Kind`: not available yet: it is or uses a Rust object
- variant `sample::whole_crate::Kind::Broken`: not available yet: it is or uses a Rust object
- type alias `sample::whole_crate::Outcome`: not available yet: it is another name for a type
- module `sample::whole_crate::bool`: offered
- module `sample::written_in_two_ways`: offered
- struct `sample::written_in_two_ways::Holder`: not available yet: it is or uses a Rust object
- field `sample::written_in_two_ways::Holder::0`: not available yet: it is or uses a Rust object
- function `sample::written_in_two_ways::Holder::as_itself`: not available yet: it is or uses a Rust object, and it takes or returns a function
- function `sample::written_in_two_ways::Holder::by_its_name`: not available yet: it is or uses a Rust object, and it takes or returns a function
- module `sample::written_in_two_ways::alias`: offered
- type alias `sample::written_in_two_ways::alias::Names`: not available yet: it is another name for a type
- function `sample::written_in_two_ways::alias::by_its_name`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type, and it uses an `Option`
- function `sample::written_in_two_ways::alias::written_out`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type, and it uses an `Option`
- module `sample::written_in_two_ways::any_value`: offered
- function `sample::written_in_two_ways::any_value::named`: offered as `(f64) -> ()` or `(&str) -> ()`
- function `sample::written_in_two_ways::any_value::unnamed`: offered as `(f64) -> ()` or `(&str) -> ()`
- module `sample::written_in_two_ways::any_value_behind_a_reference`: offered
- function `sample::written_in_two_ways::any_value_behind_a_reference::named`: offered as `(&str) -> ()`
- function `sample::written_in_two_ways::any_value_behind_a_reference::unnamed`: offered as `(&str) -> ()`
- module `sample::written_in_two_ways::any_value_deep_inside`: offered
- function `sample::written_in_two_ways::any_value_deep_inside::named`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type, and it uses an `Option`
- function `sample::written_in_two_ways::any_value_deep_inside::unnamed`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type, and it uses an `Option`
- module `sample::written_in_two_ways::any_value_in_an_object`: offered
- function `sample::written_in_two_ways::any_value_in_an_object::named`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type
- function `sample::written_in_two_ways::any_value_in_an_object::unnamed`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type
- module `sample::written_in_two_ways::any_value_in_an_option`: offered
- function `sample::written_in_two_ways::any_value_in_an_option::named`: not available yet: it holds or returns a value of any type, and it uses an `Option`
- function `sample::written_in_two_ways::any_value_in_an_option::unnamed`: not available yet: it holds or returns a value of any type, and it uses an `Option`
- module `sample::written_in_two_ways::bound`: offered
- function `sample::written_in_two_ways::bound::after_where`: offered as `(f64) -> ()`
- function `sample::written_in_two_ways::bound::at_the_name`: offered as `(f64) -> ()`
- module `sample::written_in_two_ways::callback`: offered
- function `sample::written_in_two_ways::callback::named`: not available yet: it takes or returns a function
- function `sample::written_in_two_ways::callback::unnamed`: not available yet: it takes or returns a function
- module `sample::written_in_two_ways::callback_in_an_object`: offered
- function `sample::written_in_two_ways::callback_in_an_object::after_where`: not available yet: it is or uses a Rust object, and it takes or returns a function
- function `sample::written_in_two_ways::callback_in_an_object::unnamed`: not available yet: it is or uses a Rust object, and it takes or returns a function
- module `sample::written_in_two_ways::default_of_an_object`: offered
- function `sample::written_in_two_ways::default_of_an_object::left_out`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type
- function `sample::written_in_two_ways::default_of_an_object::written_out`: not available yet: it is or uses a Rust object, and it holds or returns a value of any type
- module `sample::written_in_two_ways::lifetime_of_an_object`: offered
- struct `sample::written_in_two_ways::lifetime_of_an_object::Line`: not available yet: it is or uses a Rust object
- field `sample::written_in_two_ways::lifetime_of_an_object::Line::0`: not available yet: it is or uses a Rust object
- function `sample::written_in_two_ways::lifetime_of_an_object::left_out`: not available yet: it is or uses a Rust object
- function `sample::written_in_two_ways::lifetime_of_an_object::written_out`: not available yet: it is or uses a Rust object
- module `sample::written_in_two_ways::many_parts`: offered
- type alias `sample::written_in_two_ways::many_parts::Same`: not available yet: it is another name for a type
- function `sample::written_in_two_ways::many_parts::by_itself`: not available yet: it uses a tuple
- function `sample::written_in_two_ways::many_parts::through_an_alias`: not available yet: it uses a tuple
- module `sample::written_in_two_ways::names_in_another_order`: offered
- function `sample::written_in_two_ways::names_in_another_order::backwards`: offered as `(f64, f64) -> ()` or `(&str, f64) -> ()` or `(f64, &str) -> ()` or `(&str, &str) -> ()`
- function `sample::written_in_two_ways::names_in_another_order::forwards`: offered as `(f64, f64) -> ()` or `(&str, f64) -> ()` or `(f64, &str) -> ()` or `(&str, &str) -> ()`
- module `sample::written_in_two_ways::result_of_an_alias`: offered
- type alias `sample::written_in_two_ways::result_of_an_alias::Outcome`: not available yet: it is another name for a type
- function `sample::written_in_two_ways::result_of_an_alias::by_its_name`: offered as `() -> u32, or the error 'http_parse_error'`
- function `sample::written_in_two_ways::result_of_an_alias::written_out`: offered as `() -> u32, or the error 'http_parse_error'`
