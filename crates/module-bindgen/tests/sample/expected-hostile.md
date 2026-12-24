# What scripts get of `hostile`

| listed below | offered | not available |
|---|---|---|
| all | 36 | 23 |
| associated function | 6 | 3 |
| associated type | 0 | 2 |
| crate | 1 | 0 |
| enum | 1 | 0 |
| field | 0 | 2 |
| function | 12 | 6 |
| method | 0 | 1 |
| module | 8 | 0 |
| struct | 5 | 0 |
| trait | 0 | 5 |
| type alias | 3 | 2 |
| variant | 0 | 2 |

## Every public item

- associated function `<dyn hostile::nameless::Shape + std::marker::Send>::unit_to_send`: not available: the crate has no name for the type that it is in
- associated function `<dyn hostile::nameless::Shape>::unit`: not available: the crate has no name for the type that it is in
- crate `hostile`: a table
- module `hostile::aliases`: a table
- type alias `hostile::aliases::Associated`: a table
- associated function `hostile::aliases::Associated::count`: offered as `() -> u32`
- type alias `hostile::aliases::Clock`: a table
- associated function `hostile::aliases::Clock::now`: offered as `() -> u64`
- type alias `hostile::aliases::OfAByte`: a table
- associated function `hostile::aliases::OfAByte::of_a_byte`: offered as `() -> ()`
- type alias `hostile::aliases::Outcome`: not available: scripts only get functions
- module `hostile::built`: a table
- type alias `hostile::built::AliasWithoutEnd`: not available: scripts only get functions
- trait `hostile::built::Endless`: not available: scripts only get functions
- trait `hostile::built::Grows`: not available: scripts only get functions
- associated type `hostile::built::Grows::Next`: not available: scripts only get functions
- trait `hostile::built::Leads`: not available: scripts only get functions
- associated type `hostile::built::Leads::To`: not available: scripts only get functions
- struct `hostile::built::Wrapped`: a table
- function `hostile::built::bound_without_end`: not available: rustc finds no end to its bounds
- function `hostile::built::fails_deep_inside`: offered as `(&str) -> ()`
- function `hostile::built::fails_directly`: offered as `(f64) -> ()`
- function `hostile::built::type_without_end`: not available: rustc refuses it: reached the recursion limit while instantiating `type_without_end::wrap::<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<Wrapped<f64>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>`
- module `hostile::hidden`: a table
- struct `hostile::hidden::Till`: a table
- associated function `hostile::hidden::Till::open`: offered as `() -> ()`
- module `hostile::hidden::brought`: a table
- function `hostile::hidden::brought::price`: offered as `() -> u32`
- function `hostile::hidden::out_of_a_hidden_module`: offered as `() -> ()`
- module `hostile::nameless`: a table
- trait `hostile::nameless::Shape`: not available: scripts only get functions
- method `hostile::nameless::Shape::area`: not available: it belongs to a trait
- module `hostile::reasons`: a table
- struct `hostile::reasons::String`: a table
- function `hostile::reasons::many_choices`: not available: it takes more arguments than `luau-vm` passes
- function `hostile::reasons::neither_number_nor_text`: not available: none of these holds: `f64: Into<u32>`, `&str: Into<u32>`
- function `hostile::reasons::own_string`: not available: it takes `hostile::reasons::String`
- function `hostile::reasons::string_of_rust`: not available: it takes `std::string::String`
- module `hostile::results`: a table
- struct `hostile::results::Borrows`: a table
- function `hostile::results::error_that_borrows`: offered as `(&str) -> (), or the error 'borrows'`
- function `hostile::results::named_lifetime`: offered as `(&str) -> &str`
- function `hostile::results::never`: offered as `() -> ()`
- function `hostile::results::of_another_library`: offered as `(f64) -> f64`
- function `hostile::results::text_for_ever`: offered as `(f64) -> &str`
- function `hostile::results::text_for_ever_or_error`: offered as `(&str) -> &str, or the error 'error'`
- function `hostile::results::text_of_the_argument_or_error`: offered as `(&str) -> &str, or the error 'utf8_error'`
- module `hostile::same_path`: a table
- struct `hostile::same_path::Box`: a table
- associated function `hostile::same_path::Box::size`: offered as `() -> u32`
- enum `hostile::same_path::Shape`: a table
- variant `hostile::same_path::Shape::Circle`: not available: scripts only get functions
- associated function `hostile::same_path::Shape::Circle`: not available: a module, a type or a variant has the same path
- field `hostile::same_path::Shape::Circle::0`: not available: scripts only get functions
- variant `hostile::same_path::Shape::Square`: not available: scripts only get functions
- associated function `hostile::same_path::Shape::Square`: offered as `() -> f64`
- field `hostile::same_path::Shape::Square::side`: not available: scripts only get functions
- trait `hostile::same_path::price`: not available: scripts only get functions
- function `hostile::same_path::price`: offered as `() -> f64`
