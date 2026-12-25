# What scripts get of `hostile`

| listed below | offered | not available |
|---|---|---|
| all | 78 | 48 |
| associated constant | 0 | 1 |
| associated function | 17 | 9 |
| associated type | 0 | 2 |
| crate | 1 | 2 |
| enum | 2 | 0 |
| field | 0 | 7 |
| function | 17 | 10 |
| method | 2 | 2 |
| module | 14 | 0 |
| struct | 10 | 0 |
| trait | 0 | 7 |
| type alias | 13 | 4 |
| variant | 2 | 4 |

## Every public item

- associated function `<dyn hostile::nameless::Shape + std::marker::Send>::unit_to_send`: not available: the crate has no name for the type that it is in
- associated function `<dyn hostile::nameless::Shape>::unit`: not available: the crate has no name for the type that it is in
- associated function `<dyn hostile::nameless::but_for_an_alias::Named + std::marker::Send>::unit_to_send`: not available: the crate has no name for the type that it is in
- crate `hostile`: a table
- module `hostile::aliases`: a table
- type alias `hostile::aliases::Associated`: a table
- associated function `hostile::aliases::Associated::count`: offered as `() -> u32`
- type alias `hostile::aliases::Byte`: a table
- associated function `hostile::aliases::Byte::size`: offered as `() -> f64`
- type alias `hostile::aliases::Clock`: a table
- associated function `hostile::aliases::Clock::now`: offered as `() -> u64`
- type alias `hostile::aliases::Data`: a table
- field `hostile::aliases::Data::shown`: not available: scripts only get functions
- struct `hostile::aliases::Named`: a table
- associated function `hostile::aliases::Named::size`: not available: nothing in a call tells rustc its type parameter `T`
- struct `hostile::aliases::New`: a table
- associated function `hostile::aliases::New::new`: offered as `() -> f64`
- type alias `hostile::aliases::OfAByte`: a table
- associated function `hostile::aliases::OfAByte::of_a_byte`: offered as `() -> ()`
- associated function `hostile::aliases::OfAByte::take`: offered as `(u8) -> ()`
- type alias `hostile::aliases::OfANumber`: a table
- associated function `hostile::aliases::OfANumber::of_a_number`: offered as `() -> ()`
- associated function `hostile::aliases::OfANumber::take`: offered as `(f64) -> ()`
- type alias `hostile::aliases::OfBytes`: a table
- associated function `hostile::aliases::OfBytes::take`: not available: it takes `Vec<u8>`
- type alias `hostile::aliases::Old`: not available: scripts only get functions
- type alias `hostile::aliases::Outcome`: not available: scripts only get functions
- type alias `hostile::aliases::Same`: not available: scripts only get functions
- type alias `hostile::aliases::SameClock`: a table
- associated function `hostile::aliases::SameClock::now`: offered as `() -> u64`
- type alias `hostile::aliases::Shape`: a table
- variant `hostile::aliases::Shape::Circle`: not available: it gives `aliases::private::Shape<f64>`
- field `hostile::aliases::Shape::Circle::0`: not available: scripts only get functions
- variant `hostile::aliases::Shape::Dot`: not available: scripts only get functions
- variant `hostile::aliases::Shape::Square`: not available: scripts only get functions
- field `hostile::aliases::Shape::Square::side`: not available: scripts only get functions
- associated function `hostile::aliases::Shape::corners`: offered as `(f64) -> u32`
- module `hostile::built`: a table
- type alias `hostile::built::AliasWithoutEnd`: not available: scripts only get functions
- trait `hostile::built::Endless`: not available: scripts only get functions
- trait `hostile::built::Grows`: not available: scripts only get functions
- associated type `hostile::built::Grows::Next`: not available: scripts only get functions
- trait `hostile::built::Known`: not available: scripts only get functions
- associated constant `hostile::built::Known::IS_NUMBER`: not available: scripts only get functions
- trait `hostile::built::Leads`: not available: scripts only get functions
- associated type `hostile::built::Leads::To`: not available: scripts only get functions
- struct `hostile::built::Pair`: a table
- associated function `hostile::built::Pair::count`: not available: nothing in a call tells rustc its type parameter `T`
- type alias `hostile::built::PairOfNumbers`: a table
- associated function `hostile::built::PairOfNumbers::count`: not available: rustc gives up on its bounds
- struct `hostile::built::Wrapped`: a table
- function `hostile::built::bound_without_end_for_numbers`: offered as `(&str) -> ()`
- function `hostile::built::fails_deep_inside`: offered as `(&str) -> ()`
- function `hostile::built::fails_directly`: offered as `(f64) -> ()`
- function `hostile::built::fails_with_two_lines`: not available: rustc refuses it: evaluation panicked: the first line, and the second
- module `hostile::built::one`: a table
- function `hostile::built::one::long`: offered as `(f64) -> std::string::String`
- function `hostile::built::one_label_for_all`: offered as `(f64) -> std::string::String`
- module `hostile::built::other`: a table
- function `hostile::built::other::long`: not available: rustc refuses it: symbol 'one_label_for_two' is already defined
- function `hostile::built::type_without_end`: not available: rustc refuses it: reached the recursion limit while instantiating `wrap::<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<_>>>>>>>>>>>>>>>>>>>>>>`
- module `hostile::free_paths`: a table
- struct `hostile::free_paths::A`: a table
- associated function `hostile::free_paths::A::inside`: offered as `() -> ()`
- module `hostile::free_paths::alpha`: a table
- function `hostile::free_paths::beta`: offered as `() -> u32`
- module `hostile::hidden`: a table
- type alias `hostile::hidden::Shown`: a table
- field `hostile::hidden::Shown::field`: not available: scripts only get functions
- associated function `hostile::hidden::Shown::new`: offered as `() -> ()`
- struct `hostile::hidden::Till`: a table
- associated function `hostile::hidden::Till::open`: offered as `() -> ()`
- module `hostile::hidden::brought`: a table
- function `hostile::hidden::brought::price`: offered as `() -> u32`
- function `hostile::hidden::out_of_a_hidden_module`: offered as `() -> ()`
- module `hostile::hidden_by_a_variant`: a table
- enum `hostile::hidden_by_a_variant::Answer`: a table
- variant `hostile::hidden_by_a_variant::Answer::Ready`: offered as `(u32) -> Answer`
- associated function `hostile::hidden_by_a_variant::Answer::Ready`: not available: in Rust, its path leads to the variant with the same name
- field `hostile::hidden_by_a_variant::Answer::Ready::0`: not available: scripts only get functions
- method `hostile::hidden_by_a_variant::Answer::map_err`: not available: none of these holds: `f64: FnOnce(std::io::Error)`, `&str: FnOnce(std::io::Error)`
- crate `hostile::hidden_crate`: not available: a compiled crate does not say whether its `extern crate` is hidden
- function `hostile::hidden_in_a_block`: not available: a compiled crate does not say whether its `extern` block is hidden
- module `hostile::nameless`: a table
- trait `hostile::nameless::Shape`: not available: scripts only get functions
- method `hostile::nameless::Shape::area`: not available: it belongs to a trait
- module `hostile::nameless::but_for_an_alias`: a table
- type alias `hostile::nameless::but_for_an_alias::AnyNamed`: a table
- associated function `hostile::nameless::but_for_an_alias::AnyNamed::unit`: offered as `() -> ()`
- type alias `hostile::nameless::but_for_an_alias::AnyPrivate`: a table
- associated function `hostile::nameless::but_for_an_alias::AnyPrivate::of_a_private_trait`: offered as `() -> ()`
- trait `hostile::nameless::but_for_an_alias::Named`: not available: scripts only get functions
- module `hostile::reasons`: a table
- struct `hostile::reasons::String`: a table
- function `hostile::reasons::many_choices`: not available: it takes more arguments than `luau-vm` passes
- function `hostile::reasons::neither_number_nor_text`: not available: none of these holds: `f64: Into<u32>`, `&str: Into<u32>`
- function `hostile::reasons::own_string`: offered as `(hostile::reasons::String) -> ()`
- function `hostile::reasons::string_of_rust`: not available: it takes `std::string::String`
- function `hostile::reasons::type_that_doubles`: not available: it takes `((((((((((((f64, f64), (f64, f64)), ((f64, f64), (f64, f64))), (((f64, f64), (f64, f64)), ((f64, f64), (f64, f64)))), ((((f64, f64), (f64, f64)), ((f64, f64), _)), _)), _), _), _), _), _), _), _)`
- module `hostile::results`: a table
- struct `hostile::results::Borrows`: a table
- struct `hostile::results::SaysAnotherThing`: a table
- method `hostile::results::SaysAnotherThing::kind`: offered as `(&SaysAnotherThing) -> &str`
- method `hostile::results::SaysAnotherThing::to_string`: offered as `(&SaysAnotherThing) -> u32`
- function `hostile::results::error_that_borrows`: offered as `(&str) -> (), or the error 'borrows'`
- function `hostile::results::error_with_a_method_to_string`: offered as `() -> (), or an error by its kind, else 'says_another_thing'`
- function `hostile::results::named_lifetime`: offered as `(&str) -> &str`
- function `hostile::results::never`: offered as `() -> ()`
- function `hostile::results::text_for_ever`: offered as `(f64) -> &str`
- function `hostile::results::text_for_ever_or_error`: offered as `(&str) -> &str, or the error 'error'`
- function `hostile::results::text_of_the_argument_or_error`: offered as `(&str) -> &str, or the error 'utf8_error'`
- module `hostile::same_path`: a table
- struct `hostile::same_path::Box`: a table
- associated function `hostile::same_path::Box::size`: offered as `() -> u32`
- enum `hostile::same_path::Shape`: a table
- variant `hostile::same_path::Shape::Circle`: offered as `(f64) -> hostile::same_path::Shape`
- associated function `hostile::same_path::Shape::Circle`: not available: in Rust, its path leads to the variant with the same name
- field `hostile::same_path::Shape::Circle::0`: not available: scripts only get functions
- variant `hostile::same_path::Shape::Square`: not available: scripts only get functions
- associated function `hostile::same_path::Shape::Square`: offered as `() -> f64`
- field `hostile::same_path::Shape::Square::side`: not available: scripts only get functions
- trait `hostile::same_path::price`: not available: scripts only get functions
- function `hostile::same_path::price`: offered as `() -> f64`
- crate `hostile::shown_crate`: not available: a compiled crate does not say whether its `extern crate` is hidden
- function `hostile::shown_in_a_block`: not available: a compiled crate does not say whether its `extern` block is hidden
- function `hostile::unsafe_in_a_block`: not available: it is unsafe
