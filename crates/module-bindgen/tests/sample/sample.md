# What scripts get of `sample`

| public items | offered | not available yet | not available |
|---|---|---|---|
| all | 154 | 165 | 25 |
| associated constant | 0 | 2 | 0 |
| associated type | 0 | 2 | 0 |
| constant | 0 | 1 | 0 |
| crate | 0 | 2 | 0 |
| enum | 0 | 6 | 0 |
| field | 0 | 8 | 0 |
| function | 89 | 84 | 21 |
| macro | 0 | 0 | 1 |
| module | 58 | 0 | 1 |
| primitive type | 1 | 0 | 1 |
| re-export | 0 | 6 | 0 |
| static | 0 | 1 | 1 |
| struct | 6 | 28 | 0 |
| trait | 0 | 3 | 0 |
| type alias | 0 | 11 | 0 |
| union | 0 | 1 | 0 |
| variant | 0 | 10 | 0 |

For 6 of the offered functions, rustc still has to say which types fit.
49 implementations of traits are not listed. What they give to a type is not available yet.
Not listed, because rustdoc does not tell about it: what is `#[doc(hidden)]`, methods in `impl dyn Trait`, and what a crate adds to slices, arrays, references and raw pointers of another one.

| not available, because | items |
|---|---|
| its caller must name a Rust type | 9 |
| it is not in stable Rust | 4 |
| it uses a private type, so only its own crate can call it | 3 |
| its caller must choose a constant when it is compiled | 3 |
| it is unsafe | 2 |
| it needs a processor with special features | 2 |
| it is a macro, which only Rust source can use | 1 |
| it uses a raw pointer, which only unsafe code can follow | 1 |

| not available yet, because | items | for no other reason |
|---|---|---|
| it is or uses a Rust object | 66 | 61 |
| it holds or returns a value of any type | 13 | 7 |
| it is another name for a type | 11 | 11 |
| it fails with a type that does not always implement `Error` | 11 | 9 |
| another item has the same path | 11 | 9 |
| rustdoc's JSON, as it was given, says too little about it | 10 | 10 |
| it uses a generic type for one type of value, as in `Vec<u8>` | 8 | 2 |
| it is or uses a trait | 8 | 8 |
| it takes or returns a function | 7 | 4 |
| it uses a `bool` | 7 | 2 |
| it takes a text that must never go away (`&'static str`) | 6 | 6 |
| it uses an `Option` | 5 | 1 |
| it uses a reference to a plain value, or one that can change it | 4 | 2 |
| it is a constant or a static | 4 | 3 |
| it has a condition that Rust only checks in a call | 4 | 4 |
| it uses a tuple | 2 | 1 |
| it can take more than 8 arguments | 2 | 2 |
| it uses a type that depends on another one, as in `I::Item` | 1 | 0 |
| it uses a slice or an array | 1 | 1 |
| it uses a `Result` other than as its own result | 1 | 1 |
| it uses a `char` | 1 | 1 |
| it takes a `String` | 1 | 1 |
| it uses a path or another text of the system | 1 | 1 |
| it uses a float other than `f64` | 1 | 1 |
| it uses a 128-bit integer | 1 | 1 |
| it is async | 1 | 1 |

## Every public item

- primitive type `never`: not available: it is not in stable Rust (`never`)
- module `sample`: offered; also `sample::itself`
- enum `sample::Direction`: not available yet: it is or uses a Rust object
- variant `sample::Direction::Up`: not available yet: it is or uses a Rust object; also `sample::directions::Up`
- module `sample::ambiguous_inside`: offered
- function `sample::ambiguous_inside::both`: not available yet: another item has the same path
- function `sample::ambiguous_inside::own`: offered as `() -> ()`
- function `sample::ambiguous_inside::upper`: not available yet: another item has the same path
- module `sample::constructors`: offered
- enum `sample::constructors::Kind`: not available yet: it is or uses a Rust object
- variant `sample::constructors::Listed`: not available yet: it is or uses a Rust object; also `sample::constructors::Kind::Listed`
- field `sample::constructors::Listed::0`: not available yet: it is or uses a Rust object; also `sample::constructors::Kind::Listed::0`
- variant `sample::constructors::ListedWithNames`: not available yet: it is or uses a Rust object; also `sample::constructors::Kind::ListedWithNames`
- struct `sample::constructors::Private`: not available yet: it is or uses a Rust object
- enum `sample::constructors::Shape`: not available yet: it is or uses a Rust object
- struct `sample::constructors::Tuple`: not available yet: it is or uses a Rust object
- field `sample::constructors::Tuple::0`: not available yet: it is or uses a Rust object
- struct `sample::constructors::Unit`: not available yet: it is or uses a Rust object
- variant `sample::constructors::UnitVariant`: not available yet: it is or uses a Rust object; also `sample::constructors::Shape::UnitVariant`
- variant `sample::constructors::VariantWithNames`: not available yet: it is or uses a Rust object; also `sample::constructors::Shape::VariantWithNames`
- struct `sample::constructors::WithNames`: not available yet: it is or uses a Rust object
- module `sample::constructors::functions`: offered
- function `sample::constructors::functions::Listed`: offered as `() -> ()`
- function `sample::constructors::functions::ListedWithNames`: offered as `() -> ()`
- function `sample::constructors::functions::Private`: offered as `() -> ()`
- function `sample::constructors::functions::Tuple`: offered as `() -> ()`
- function `sample::constructors::functions::Unit`: offered as `() -> ()`
- function `sample::constructors::functions::UnitVariant`: offered as `() -> ()`
- function `sample::constructors::functions::VariantWithNames`: offered as `() -> ()`
- function `sample::constructors::functions::WithNames`: offered as `() -> ()`
- crate `sample::core`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `sample::crates`: offered
- module `sample::directions`: offered
- module `sample::function_and_table`: offered
- module `sample::function_and_table::function`: offered, which a script writes as `["function"]`
- function `sample::function_and_table::function::name`: offered as `() -> ()`
- function `sample::function_and_table::function::name_of_a_type`: offered as `() -> ()`
- module `sample::function_and_table::table`: offered
- module `sample::function_and_table::table::name`: offered
- function `sample::function_and_table::table::name::inside`: offered as `() -> ()`
- struct `sample::function_and_table::table::name_of_a_type`: not available yet: it is or uses a Rust object
- module `sample::function_and_value`: offered
- enum `sample::function_and_value::Either`: not available yet: it is or uses a Rust object
- variant `sample::function_and_value::Either::Variant`: not available yet: it is or uses a Rust object
- function `sample::function_and_value::Either::Variant`: not available yet: another item has the same path
- struct `sample::function_and_value::Unit`: not available yet: it is or uses a Rust object; also `sample::function_and_value::value::Unit`
- module `sample::function_and_value::function`: offered, which a script writes as `["function"]`
- function `sample::function_and_value::function::Unit`: offered as `() -> ()`
- module `sample::function_and_value::value`: offered
- module `sample::glob_back`: offered
- function `sample::glob_back::in_both`: offered as `(i8) -> ()`
- module `sample::glob_back::inner`: offered; also `sample::glob_back::inner::inner`
- function `sample::glob_back::inner::in_both`: not available yet: another item has the same path
- module `sample::hidden_by_private`: offered
- module `sample::hidden_by_private::functions`: offered
- function `sample::hidden_by_private::functions::only_for_the_crate`: offered as `() -> ()`
- function `sample::hidden_by_private::functions::private`: offered as `() -> ()`
- function `sample::hidden_by_private::functions::private_type`: offered as `() -> ()`
- function `sample::hidden_by_the_other`: offered as `() -> ()`
- module `sample::hidden_import`: offered
- function `sample::hidden_import::declared`: offered as `(u8) -> ()`
- function `sample::hidden_import::declared_too`: offered as `(u8) -> ()`
- function `sample::hidden_only_outside`: offered as `() -> ()`
- module `sample::implementations`: offered
- struct `sample::implementations::Public`: not available yet: it is or uses a Rust object
- trait `sample::implementations::Trait`: not available yet: it is or uses a trait
- module `sample::inner`: offered; also `sample::inner::inner`
- function `sample::inner::hidden_only_outside`: offered as `() -> u32`
- module `sample::insides`: not available: it is not in stable Rust (`insides`); also `sample::whole_crate::insides`; also `sample::crates::used_crate::insides`
- function `sample::insides::hidden_away`: not available: it is not in stable Rust (`insides`); also `sample::whole_crate::insides::hidden_away`; also `sample::crates::used_crate::insides::hidden_away`
- module `sample::looks_back`: offered; also `sample::private_loop::looks_back`; also `sample::looks_back::private_loop::looks_back`
- module `sample::module_over_struct`: offered
- module `sample::module_over_struct::name`: offered
- function `sample::module_over_struct::name::inside`: offered as `() -> ()`
- module `sample::nameless`: offered
- module `sample::nameless::inner`: offered
- function `sample::nameless::inner::function`: offered as `() -> ()`, which a script writes as `["function"]`
- module `sample::never`: offered
- static `sample::never::CHANGES`: not available: it is unsafe
- type alias `sample::never::ItemOf`: not available yet: it is another name for a type
- type alias `sample::never::MaybeItemOf`: not available yet: it is another name for a type
- struct `sample::never::Sized`: not available yet: it is or uses a Rust object
- function `sample::never::Sized::size`: not available: its caller must choose a constant when it is compiled
- function `sample::never::names_a_callback`: not available: its caller must name a Rust type
- function `sample::never::names_a_constant`: not available: its caller must choose a constant when it is compiled
- function `sample::never::names_a_constant_of_the_result`: not available: its caller must choose a constant when it is compiled
- function `sample::never::names_a_type`: not available: its caller must name a Rust type
- function `sample::never::names_a_type_in_a_bound`: not available: its caller must name a Rust type
- function `sample::never::names_what_a_known_type_is_made_from`: not available: its caller must name a Rust type
- function `sample::never::names_what_a_known_type_is_multiplied_with`: not available: its caller must name a Rust type
- function `sample::never::names_which_other_items_are_the_same`: not available: its caller must name a Rust type
- function `sample::never::names_whose_item`: not available: its caller must name a Rust type
- function `sample::never::names_whose_item_is_the_result`: not available: its caller must name a Rust type
- function `sample::never::names_whose_item_through_an_alias`: not available: its caller must name a Rust type
- function `sample::never::pointer`: not available: it uses a raw pointer, which only unsafe code can follow
- function `sample::never::private_error`: not available: it uses a private type, so only its own crate can call it
- function `sample::never::processor`: not available: it needs a processor with avx2
- function `sample::never::unsafe_function`: not available: it is unsafe
- function `sample::never::uses_a_private_type`: not available: it uses a private type, so only its own crate can call it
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
- function `sample::not_yet::Defaulted::name`: not available yet: another item has the same path
- function `sample::not_yet::Defaulted::name`: not available yet: it uses a generic type for one type of value, as in `Vec<u8>`, and another item has the same path
- type alias `sample::not_yet::Eternal`: not available yet: it is another name for a type
- struct `sample::not_yet::Fixed`: not available yet: it is or uses a Rust object
- function `sample::not_yet::Fixed::count`: not available yet: it uses a generic type for one type of value, as in `Vec<u8>`
- struct `sample::not_yet::Generic`: not available yet: it is or uses a Rust object
- field `sample::not_yet::Generic::0`: not available yet: it is or uses a Rust object
- function `sample::not_yet::Generic::count`: not available yet: it holds or returns a value of any type
- struct `sample::not_yet::Grid`: not available yet: it is or uses a Rust object
- function `sample::not_yet::Grid::length`: not available yet: it is or uses a Rust object, and it uses a generic type for one type of value, as in `Vec<u8>`
- function `sample::not_yet::Grid::size`: not available yet: it uses a generic type for one type of value, as in `Vec<u8>`
- struct `sample::not_yet::Keeper`: not available yet: it is or uses a Rust object
- field `sample::not_yet::Keeper::0`: not available yet: it is or uses a Rust object
- function `sample::not_yet::Keeper::keeps_a_text`: not available yet: it takes a text that must never go away (`&'static str`)
- function `sample::not_yet::Keeper::needs_a_trait_for_itself`: not available yet: it has a condition that Rust only checks in a call
- struct `sample::not_yet::Keeps`: not available yet: it is or uses a Rust object
- function `sample::not_yet::Keeps::length`: not available yet: it takes a text that must never go away (`&'static str`)
- struct `sample::not_yet::Object`: not available yet: it is or uses a Rust object
- function `sample::not_yet::Object::consumed`: not available yet: it is or uses a Rust object
- field `sample::not_yet::Object::field`: not available yet: it is or uses a Rust object
- struct `sample::not_yet::OnlyFour`: not available yet: it is or uses a Rust object
- struct `sample::not_yet::OnlyKind`: not available yet: it is or uses a Rust object
- function `sample::not_yet::OnlyKind::kind`: not available yet: it is or uses a Rust object
- union `sample::not_yet::Overlap`: not available yet: it is or uses a Rust object
- field `sample::not_yet::Overlap::whole`: not available yet: it is or uses a Rust object
- struct `sample::not_yet::Pair`: not available yet: it is or uses a Rust object
- type alias `sample::not_yet::Row`: not available yet: it is another name for a type
- static `sample::not_yet::STATIC`: not available yet: it is a constant or a static
- type alias `sample::not_yet::SomePairs`: not available yet: it is another name for a type
- struct `sample::not_yet::Square`: not available yet: it is or uses a Rust object
- trait `sample::not_yet::Trait`: not available yet: it is or uses a trait
- associated constant `sample::not_yet::Trait::CONSTANT`: not available yet: it is a constant or a static
- associated type `sample::not_yet::Trait::Type`: not available yet: it is or uses a trait
- function `sample::not_yet::Trait::method`: not available yet: it is or uses a trait
- trait `sample::not_yet::Twins`: not available yet: it is or uses a trait
- associated constant `sample::not_yet::Twins::Same`: not available yet: it is a constant or a static, and another item has the same path
- associated type `sample::not_yet::Twins::Same`: not available yet: it is or uses a trait
- function `sample::not_yet::any_number_of_arguments`: not available yet: it can take more than 8 arguments
- function `sample::not_yet::any_type_that_an_item_becomes`: not available yet: it holds or returns a value of any type
- function `sample::not_yet::any_type_that_an_item_becomes_after_where`: not available yet: it holds or returns a value of any type
- function `sample::not_yet::any_type_that_can_be_collected`: not available yet: it holds or returns a value of any type
- function `sample::not_yet::any_type_that_can_be_read`: not available yet: it holds or returns a value of any type, and it uses an `Option`
- function `sample::not_yet::any_type_that_fits`: not available yet: it holds or returns a value of any type
- function `sample::not_yet::any_type_that_fits_twice`: not available yet: it holds or returns a value of any type
- function `sample::not_yet::any_value`: not available yet: it holds or returns a value of any type
- function `sample::not_yet::associated`: not available yet: it holds or returns a value of any type, and it uses a type that depends on another one, as in `I::Item`, and it uses an `Option`
- function `sample::not_yet::boolean`: not available yet: it uses a `bool`
- function `sample::not_yet::borrows_a_text_twice`: not available yet: it uses a reference to a plain value, or one that can change it
- function `sample::not_yet::callback`: not available yet: it takes or returns a function
- function `sample::not_yet::callback_for_any_lifetime`: not available yet: it takes or returns a function
- function `sample::not_yet::callback_in_place`: not available yet: it takes or returns a function
- function `sample::not_yet::callback_object`: not available yet: it takes or returns a function, and it uses a reference to a plain value, or one that can change it
- function `sample::not_yet::callback_pointer`: not available yet: it takes or returns a function
- function `sample::not_yet::changes_a_number`: not available yet: it uses a reference to a plain value, or one that can change it
- function `sample::not_yet::character`: not available yet: it uses a `char`
- function `sample::not_yet::error_by_default`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::error_of_one_size`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::error_of_two_equal_sizes`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::error_through_an_alias`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::fixed_generic`: not available yet: it is or uses a Rust object, and it uses a generic type for one type of value, as in `Vec<u8>`
- function `sample::not_yet::grid_length`: not available yet: it is or uses a Rust object, and it uses a generic type for one type of value, as in `Vec<u8>`
- function `sample::not_yet::implementor`: not available yet: it is or uses a trait
- function `sample::not_yet::keeps_a_text`: not available yet: it takes a text that must never go away (`&'static str`)
- function `sample::not_yet::keeps_a_text_by_a_bound`: not available yet: it takes a text that must never go away (`&'static str`)
- function `sample::not_yet::keeps_a_text_by_a_bound_on_its_type`: not available yet: it takes a text that must never go away (`&'static str`)
- function `sample::not_yet::keeps_a_text_through_an_alias`: not available yet: it takes a text that must never go away (`&'static str`)
- function `sample::not_yet::later`: not available yet: it is async
- function `sample::not_yet::many`: not available yet: it can take more than 8 arguments
- function `sample::not_yet::needs_a_trait_for_any_lifetime`: not available yet: it has a condition that Rust only checks in a call
- function `sample::not_yet::needs_a_trait_for_the_text`: not available yet: it has a condition that Rust only checks in a call
- function `sample::not_yet::needs_what_never_holds`: not available yet: it has a condition that Rust only checks in a call
- function `sample::not_yet::nested`: not available yet: it uses a `Result` other than as its own result
- function `sample::not_yet::number_as_error`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::object_as_error`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::object_with_a_kind_as_error`: not available yet: it fails with a type that does not always implement `Error`
- function `sample::not_yet::optional`: not available yet: it uses an `Option`
- function `sample::not_yet::owned`: not available yet: it takes a `String`
- function `sample::not_yet::paths`: not available yet: it uses a path or another text of the system
- function `sample::not_yet::row_length`: not available yet: it is or uses a Rust object, and it uses a generic type for one type of value, as in `Vec<u8>`, and it uses a tuple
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
- struct `sample::offered::Full`: not available yet: it is or uses a Rust object; also `sample::looks_back::offered::Full`; also `sample::private_loop::looks_back::offered::Full`
- struct `sample::offered::HTTPParseError`: not available yet: it is or uses a Rust object; also `sample::looks_back::offered::HTTPParseError`; also `sample::private_loop::looks_back::offered::HTTPParseError`
- struct `sample::offered::KindAsNumber`: not available yet: it is or uses a Rust object; also `sample::looks_back::offered::KindAsNumber`; also `sample::private_loop::looks_back::offered::KindAsNumber`
- function `sample::offered::KindAsNumber::kind`: not available yet: it is or uses a Rust object
- struct `sample::offered::KindAsText`: not available yet: it is or uses a Rust object; also `sample::looks_back::offered::KindAsText`; also `sample::private_loop::looks_back::offered::KindAsText`
- function `sample::offered::KindAsText::kind`: not available yet: it is or uses a Rust object
- struct `sample::offered::KindForProcessor`: not available yet: it is or uses a Rust object; also `sample::looks_back::offered::KindForProcessor`; also `sample::private_loop::looks_back::offered::KindForProcessor`
- function `sample::offered::KindForProcessor::kind`: not available: it needs a processor with avx2
- struct `sample::offered::KindIsPrivate`: offered; also `sample::looks_back::offered::KindIsPrivate`; also `sample::private_loop::looks_back::offered::KindIsPrivate`
- function `sample::offered::KindIsPrivate::check`: offered as `() -> (), or the error 'kind_is_private'`
- function `sample::offered::KindIsPrivate::kind`: not available: it uses a private type, so only its own crate can call it
- struct `sample::offered::KindOfABox`: not available yet: it is or uses a Rust object; also `sample::looks_back::offered::KindOfABox`; also `sample::private_loop::looks_back::offered::KindOfABox`
- function `sample::offered::KindOfABox::kind`: not available yet: it is or uses a Rust object, and it uses a generic type for one type of value, as in `Vec<u8>`
- struct `sample::offered::KindOfAnother`: offered; also `sample::looks_back::offered::KindOfAnother`; also `sample::private_loop::looks_back::offered::KindOfAnother`
- function `sample::offered::KindOfAnother::check`: offered as `() -> (), or the error 'kind_of_another'`
- function `sample::offered::KindOfAnother::kind`: not available yet: it is or uses a Rust object
- struct `sample::offered::KindThatChanges`: not available yet: it is or uses a Rust object; also `sample::looks_back::offered::KindThatChanges`; also `sample::private_loop::looks_back::offered::KindThatChanges`
- function `sample::offered::KindThatChanges::kind`: not available yet: it is or uses a Rust object
- type alias `sample::offered::Lent`: not available yet: it is another name for a type; also `sample::looks_back::offered::Lent`; also `sample::private_loop::looks_back::offered::Lent`
- type alias `sample::offered::Outcome`: not available yet: it is another name for a type; also `sample::looks_back::offered::Outcome`; also `sample::private_loop::looks_back::offered::Outcome`
- type alias `sample::offered::ParseError`: not available yet: it is another name for a type; also `sample::looks_back::offered::ParseError`; also `sample::private_loop::looks_back::offered::ParseError`
- type alias `sample::offered::Parsed`: not available yet: it is another name for a type; also `sample::looks_back::offered::Parsed`; also `sample::private_loop::looks_back::offered::Parsed`
- struct `sample::offered::Unreadable`: offered; also `sample::looks_back::offered::Unreadable`; also `sample::private_loop::looks_back::offered::Unreadable`
- function `sample::offered::Unreadable::length`: offered as `(&'a str) -> usize`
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
- module `sample::offered::names`: offered; also `sample::looks_back::offered::names`; also `sample::private_loop::looks_back::offered::names`
- function `sample::offered::names::end`: offered as `() -> ()`, which a script writes as `["end"]`; also `sample::looks_back::offered::names::end`, which a script writes as `["end"]`; also `sample::private_loop::looks_back::offered::names::end`, which a script writes as `["end"]`
- function `sample::offered::names::gen`: offered as `() -> ()`; also `sample::looks_back::offered::names::gen`; also `sample::private_loop::looks_back::offered::names::gen`
- function `sample::offered::names::grüße`: offered as `() -> ()`, which a script writes as `["grüße"]`; also `sample::looks_back::offered::names::grüße`, which a script writes as `["grüße"]`; also `sample::private_loop::looks_back::offered::names::grüße`, which a script writes as `["grüße"]`
- function `sample::offered::names::loop`: offered as `() -> ()`; also `sample::looks_back::offered::names::loop`; also `sample::private_loop::looks_back::offered::names::loop`
- function `sample::offered::names::repeat`: offered as `() -> ()`, which a script writes as `["repeat"]`; also `sample::looks_back::offered::names::repeat`, which a script writes as `["repeat"]`; also `sample::private_loop::looks_back::offered::names::repeat`, which a script writes as `["repeat"]`
- module `sample::offered::names::type`: offered; also `sample::looks_back::offered::names::type`; also `sample::private_loop::looks_back::offered::names::type`
- function `sample::offered::names::type::plain`: offered as `() -> ()`; also `sample::looks_back::offered::names::type::plain`; also `sample::private_loop::looks_back::offered::names::type::plain`
- function `sample::offered::nothing`: offered as `() -> ()`; also `sample::renamed::end`, which a script writes as `["end"]`; also `sample::renamed::nought`; also `sample::looks_back::offered::nothing`; also `sample::private_loop::looks_back::offered::nothing`
- function `sample::offered::numbers`: offered as `(u8, u64, usize, f64) -> i64`; also `sample::looks_back::offered::numbers`; also `sample::private_loop::looks_back::offered::numbers`
- function `sample::offered::one_text_outlives_the_other`: offered as `(&'a str, &'b str) -> &'b str`; also `sample::looks_back::offered::one_text_outlives_the_other`; also `sample::private_loop::looks_back::offered::one_text_outlives_the_other`
- function `sample::offered::only_on_windows` (only on `windows`): offered as `() -> ()`; also `sample::looks_back::offered::only_on_windows` (only on `windows`); also `sample::private_loop::looks_back::offered::only_on_windows` (only on `windows`)
- function `sample::offered::open`: offered as `(P, P, Q, impl) -> ()`; also `sample::looks_back::offered::open`; also `sample::private_loop::looks_back::offered::open`
- function `sample::offered::open_beside_a_default`: offered as `(E) -> u32, or the error 'http_parse_error'`; also `sample::looks_back::offered::open_beside_a_default`; also `sample::private_loop::looks_back::offered::open_beside_a_default`
- function `sample::offered::text_for_ever`: offered as `(&str) -> &'static str`; also `sample::looks_back::offered::text_for_ever`; also `sample::private_loop::looks_back::offered::text_for_ever`
- function `sample::offered::ties_one_type_to_another`: offered as `(I) -> ()`; also `sample::looks_back::offered::ties_one_type_to_another`; also `sample::private_loop::looks_back::offered::ties_one_type_to_another`
- function `sample::offered::ties_through_a_known_type`: offered as `() -> ()`; also `sample::looks_back::offered::ties_through_a_known_type`; also `sample::private_loop::looks_back::offered::ties_through_a_known_type`
- function `sample::offered::ties_through_a_nested_item`: offered as `(I) -> ()`; also `sample::looks_back::offered::ties_through_a_nested_item`; also `sample::private_loop::looks_back::offered::ties_through_a_nested_item`
- function `sample::offered::ties_through_a_reference`: offered as `(L) -> ()`; also `sample::looks_back::offered::ties_through_a_reference`; also `sample::private_loop::looks_back::offered::ties_through_a_reference`
- function `sample::offered::ties_through_an_item`: offered as `(I) -> ()`; also `sample::looks_back::offered::ties_through_an_item`; also `sample::private_loop::looks_back::offered::ties_through_an_item`
- function `sample::offered::with_a_condition_that_always_holds`: offered as `(&str) -> ()`; also `sample::looks_back::offered::with_a_condition_that_always_holds`; also `sample::private_loop::looks_back::offered::with_a_condition_that_always_holds`
- function `sample::offered::with_a_fixed_code`: offered as `(&str) -> u32, or the error 'http_parse_error'`; also `sample::looks_back::offered::with_a_fixed_code`; also `sample::private_loop::looks_back::offered::with_a_fixed_code`
- function `sample::offered::with_a_kind_as_text`: offered as `() -> (), or an error by its kind`; also `sample::looks_back::offered::with_a_kind_as_text`; also `sample::private_loop::looks_back::offered::with_a_kind_as_text`
- function `sample::offered::with_a_kind_for_a_processor`: offered as `() -> (), or the error 'kind_for_processor'`; also `sample::looks_back::offered::with_a_kind_for_a_processor`; also `sample::private_loop::looks_back::offered::with_a_kind_for_a_processor`
- function `sample::offered::with_a_kind_that_changes_it`: offered as `() -> (), or an error by its kind`; also `sample::looks_back::offered::with_a_kind_that_changes_it`; also `sample::private_loop::looks_back::offered::with_a_kind_that_changes_it`
- function `sample::offered::with_a_kind_that_is_no_method`: offered as `() -> (), or the error 'kind_of_another'`; also `sample::looks_back::offered::with_a_kind_that_is_no_method`; also `sample::private_loop::looks_back::offered::with_a_kind_that_is_no_method`
- function `sample::offered::with_a_kind_that_is_no_name`: offered as `() -> (), or the error 'kind_as_number'`; also `sample::looks_back::offered::with_a_kind_that_is_no_name`; also `sample::private_loop::looks_back::offered::with_a_kind_that_is_no_name`
- function `sample::offered::with_a_kind_that_takes_a_box`: offered as `() -> (), or the error 'kind_of_a_box'`; also `sample::looks_back::offered::with_a_kind_that_takes_a_box`; also `sample::private_loop::looks_back::offered::with_a_kind_that_takes_a_box`
- function `sample::offered::with_a_kind_through_an_alias`: offered as `() -> (), or an error by its kind`; also `sample::looks_back::offered::with_a_kind_through_an_alias`; also `sample::private_loop::looks_back::offered::with_a_kind_through_an_alias`
- function `sample::offered::with_an_alias_of_an_error`: offered as `() -> (), or the error 'http_parse_error'`; also `sample::looks_back::offered::with_an_alias_of_an_error`; also `sample::private_loop::looks_back::offered::with_an_alias_of_an_error`
- function `sample::offered::with_an_error_of_any_size`: offered as `() -> (), or the error 'full'`; also `sample::looks_back::offered::with_an_error_of_any_size`; also `sample::private_loop::looks_back::offered::with_an_error_of_any_size`
- function `sample::offered::with_an_error_that_borrows`: offered as `(&str) -> &str, or the error 'unreadable'`; also `sample::looks_back::offered::with_an_error_that_borrows`; also `sample::private_loop::looks_back::offered::with_an_error_that_borrows`
- function `sample::offered::with_defaults_of_an_alias`: offered as `() -> u32, or the error 'http_parse_error'`; also `sample::looks_back::offered::with_defaults_of_an_alias`; also `sample::private_loop::looks_back::offered::with_defaults_of_an_alias`
- module `sample::one_item_twice`: offered
- module `sample::one_item_twice::first`: offered
- function `sample::one_item_twice::same`: offered as `() -> ()`; also `sample::one_item_twice::first::same`; also `sample::one_item_twice::second::same`
- module `sample::one_item_twice::second`: offered
- function `sample::only_ambiguous`: not available yet: another item has the same path
- function `sample::only_ambiguous`: not available yet: another item has the same path
- module `sample::primitive`: offered; also `sample::whole_crate::primitive`; also `sample::crates::used_crate::primitive`
- primitive type `sample::primitive::bool`: offered; also `sample::primitive::never`; also `sample::renamed_primitives::flag`; also `sample::renamed_primitives::from_the_root`; also `sample::renamed_primitives::not_never`; also `sample::renamed_primitives::through_a_module`; also `sample::renamed_primitives::through_two_modules`; also `sample::whole_crate::primitive::bool`; also `sample::whole_crate::primitive::never`; also `sample::crates::used_crate::primitive::bool`; also `sample::crates::used_crate::primitive::never`
- function `sample::primitive::bool::count`: offered as `() -> u32`
- function `sample::primitive::bool::count_below`: offered as `() -> u32`
- function `sample::primitive::bool::ok_or`: not available yet: it holds or returns a value of any type, and it uses a `bool`, and it fails with a type that does not always implement `Error`
- function `sample::primitive::bool::ok_or_else`: not available yet: it holds or returns a value of any type, and it takes or returns a function, and it uses a `bool`, and it fails with a type that does not always implement `Error`
- function `sample::primitive::bool::then`: not available yet: it holds or returns a value of any type, and it takes or returns a function, and it uses an `Option`, and it uses a `bool`
- function `sample::primitive::bool::then_some`: not available yet: it holds or returns a value of any type, and it uses an `Option`, and it uses a `bool`
- function `sample::primitive::bool::toggle`: not available yet: it uses a reference to a plain value, or one that can change it, and it uses a `bool`
- module `sample::private_loop`: offered; also `sample::looks_back::private_loop`; also `sample::private_loop::looks_back::private_loop`
- function `sample::reachable`: offered as `() -> ()`
- module `sample::renamed`: offered
- module `sample::renamed_primitives`: offered
- re-export `sample::swap`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `sample::text`: offered; also `sample::whole_crate::text`; also `sample::crates::used_crate::text`
- function `sample::text::shout`: offered as `(&str) -> String`; also `sample::whole_crate::text::shout`; also `sample::crates::used_crate::text::shout`
- function `sample::text::whisper`: not available: it is not in stable Rust (`whisper`); also `sample::whole_crate::text::whisper`; also `sample::crates::used_crate::text::whisper`
- module `sample::twice`: offered
- module `sample::twice::first`: offered
- function `sample::twice::first::ambiguous`: offered as `() -> ()`
- function `sample::twice::first::ambiguous_with_a_missing_one`: offered as `() -> ()`
- module `sample::twice::second`: offered
- function `sample::twice::second::ambiguous`: offered as `() -> u32`
- function `sample::twice::second::ambiguous_with_a_missing_one`: not available yet: it uses a `bool`
- module `sample::twice_around`: offered
- module `sample::twice_around::first`: offered
- struct `sample::twice_around::first::Type`: offered
- function `sample::twice_around::first::Type::in_first`: offered as `() -> ()`
- module `sample::twice_around::first::module`: offered
- module `sample::twice_around::first::module::deeper`: offered
- function `sample::twice_around::first::module::deeper::deep`: offered as `() -> ()`
- function `sample::twice_around::first::module::in_both`: offered as `() -> ()`
- function `sample::twice_around::first::module::in_first`: offered as `() -> ()`
- module `sample::twice_around::renamed`: offered; also `sample::twice_around::second::module`; also `sample::twice_around::second::renamed`
- function `sample::twice_around::renamed::in_both`: offered as `() -> u32`; also `sample::twice_around::second::module::in_both`; also `sample::twice_around::second::renamed::in_both`
- function `sample::twice_around::renamed::in_second`: offered as `() -> ()`; also `sample::twice_around::second::module::in_second`; also `sample::twice_around::second::renamed::in_second`
- module `sample::twice_around::second`: offered
- struct `sample::twice_around::second::Type`: offered
- function `sample::twice_around::second::Type::in_second`: offered as `() -> ()`
- module `sample::unresolved`: offered
- module `sample::unresolved::glob`: offered
- re-export `sample::unresolved::glob::*`: not available yet: rustdoc's JSON, as it was given, says too little about it; also `sample::unresolved::glob::more::*`
- function `sample::unresolved::glob::declared`: offered as `() -> ()`; also `sample::unresolved::glob::more::declared`
- function `sample::unresolved::glob::declared_around`: offered as `() -> ()`
- module `sample::unresolved::glob::local`: offered, which a script writes as `["local"]`
- function `sample::unresolved::glob::local::align_of`: offered as `() -> ()`
- module `sample::unresolved::glob::local::module`: offered
- function `sample::unresolved::glob::local::module::inside`: offered as `() -> ()`
- module `sample::unresolved::glob::more`: offered
- module `sample::unresolved::name`: offered
- re-export `sample::unresolved::name::fs`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `sample::unresolved::name::fs`: not available yet: another item has the same path; also `sample::unresolved::name::local::fs`
- module `sample::unresolved::name::local`: offered, which a script writes as `["local"]`
- module `sample::unresolved::name::local::fs`: offered
- function `sample::unresolved::name::local::fs::inside`: offered as `() -> ()`
- function `sample::unresolved::name::local::swap`: offered as `() -> ()`
- function `sample::unresolved::name::other`: offered as `() -> ()`; also `sample::unresolved::name::local::other`
- re-export `sample::unresolved::name::swap`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `sample::versions`: offered
- re-export `sample::versions::new_price`: not available yet: rustdoc's JSON, as it was given, says too little about it
- re-export `sample::versions::old_price`: not available yet: rustdoc's JSON, as it was given, says too little about it
- crate `sample::versions::old_version`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `sample::versions::other_price`: offered as `() -> u32`
- function `sample::versions::sum`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `sample::whole_crate`: offered; also `sample::crates::used_crate`
- struct `sample::whole_crate::Failure`: not available yet: it is or uses a Rust object; also `sample::crates::used_crate::Failure`
- function `sample::whole_crate::Failure::kind`: not available yet: it is or uses a Rust object
- enum `sample::whole_crate::Kind`: not available yet: it is or uses a Rust object; also `sample::crates::used_crate::Kind`
- variant `sample::whole_crate::Kind::Broken`: not available yet: it is or uses a Rust object
- type alias `sample::whole_crate::Outcome`: not available yet: it is another name for a type; also `sample::crates::used_crate::Outcome`
