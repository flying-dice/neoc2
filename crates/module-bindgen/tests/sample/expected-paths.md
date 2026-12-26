# What scripts get of `paths`

| listed below | offered | not available |
|---|---|---|
| all | 100 | 33 |
| associated function | 5 | 5 |
| crate | 2 | 0 |
| enum | 3 | 0 |
| field | 0 | 7 |
| function | 37 | 3 |
| macro | 0 | 1 |
| method | 2 | 5 |
| module | 40 | 4 |
| primitive type | 1 | 0 |
| struct | 8 | 1 |
| type alias | 1 | 0 |
| variant | 1 | 7 |

## Every public item

- crate `paths`: a table
- enum `paths::Direction`: a table
- variant `paths::Direction::Up`: not available: scripts only get functions
- field `paths::Direction::Up::steps`: not available: scripts only get functions
- module `paths::directions`: a table
- module `paths::function_and_table`: a table
- struct `paths::function_and_table::Type`: a table
- field `paths::function_and_table::Type::value`: not available: scripts only get functions
- module `paths::function_and_table::functions`: a table
- function `paths::function_and_table::functions::Type`: offered as `() -> ()`
- function `paths::function_and_table::functions::name`: offered as `() -> ()`
- module `paths::function_and_table::name`: a table
- function `paths::function_and_table::name::inside`: offered as `() -> ()`
- module `paths::glob_back`: a table
- function `paths::glob_back::around`: offered as `() -> ()`
- module `paths::glob_back::inner`: a table
- function `paths::glob_back::inside`: offered as `() -> ()`
- module `paths::hidden_by_constructors`: a table
- variant `paths::hidden_by_constructors::Circle`: not available: scripts only get functions
- variant `paths::hidden_by_constructors::Cube`: not available: scripts only get functions
- function `paths::hidden_by_constructors::Cube`: offered as `() -> ()`
- enum `paths::hidden_by_constructors::Shape`: a table
- variant `paths::hidden_by_constructors::Square`: offered as `(f64) -> paths::hidden_by_constructors::Shape`
- field `paths::hidden_by_constructors::Square::0`: not available: scripts only get functions
- struct `paths::hidden_by_constructors::Unfinished`: a table
- struct `paths::hidden_by_constructors::Voice`: a table
- associated function `paths::hidden_by_constructors::Voice::is_low`: not available: it is not in stable Rust (`whisper`)
- associated function `paths::hidden_by_constructors::Voice::is_low`: not available: it is not in stable Rust (`whisper`)
- associated function `paths::hidden_by_constructors::Voice::size`: not available: nothing in a call tells rustc its type parameter `T`
- struct `paths::hidden_by_constructors::braces`: a table
- module `paths::hidden_by_constructors::functions`: a table
- function `paths::hidden_by_constructors::functions::Circle`: offered as `() -> ()`
- function `paths::hidden_by_constructors::functions::Square`: offered as `() -> ()`
- function `paths::hidden_by_constructors::functions::Unfinished`: offered as `() -> ()`
- function `paths::hidden_by_constructors::functions::Voice`: offered as `() -> ()`
- function `paths::hidden_by_constructors::functions::braces`: offered as `() -> ()`
- function `paths::hidden_by_constructors::functions::tuple`: offered as `() -> ()`
- function `paths::hidden_by_constructors::functions::unit`: offered as `() -> ()`
- struct `paths::hidden_by_constructors::tuple`: a table
- field `paths::hidden_by_constructors::tuple::0`: not available: scripts only get functions
- struct `paths::hidden_by_constructors::unit`: a table
- module `paths::hidden_by_private`: a table
- module `paths::hidden_by_private::functions`: a table
- module `paths::hidden_by_private::functions::only_a_module`: a table
- function `paths::hidden_by_private::functions::private`: offered as `() -> ()`
- function `paths::hidden_by_private::functions::private_use`: offered as `() -> ()`
- function `paths::hidden_by_private::only_a_module`: offered as `() -> ()`
- module `paths::hidden_by_public`: a table
- module `paths::hidden_by_public::functions`: a table
- function `paths::hidden_by_public::functions::name`: offered as `() -> ()`
- function `paths::hidden_by_public::name`: offered as `() -> ()`
- module `paths::hides_variants`: a table
- function `paths::hides_variants::Circle`: offered as `() -> u32`
- variant `paths::hides_variants::Circle`: not available: scripts only get functions
- function `paths::hides_variants::Cube`: offered as `(f64) -> paths::hides_variants::Shape`
- variant `paths::hides_variants::Cube`: not available: rustc refuses it: its path leads to another item
- field `paths::hides_variants::Cube::0`: not available: scripts only get functions
- enum `paths::hides_variants::Shape`: a table
- function `paths::hides_variants::Square`: offered as `() -> u32`
- variant `paths::hides_variants::Square`: not available: rustc refuses it: this function takes 0 arguments but 1 argument was supplied
- field `paths::hides_variants::Square::0`: not available: scripts only get functions
- module `paths::insides`: not available: it is not in stable Rust (`insides`)
- function `paths::insides::hidden_away`: not available: it is not in stable Rust (`insides`)
- module `paths::keyword`: a table
- function `paths::keyword::sun`: offered as `() -> ()`
- module `paths::like_a_method`: a table
- function `paths::like_a_method::count`: offered as `(u32) -> ()`
- module `paths::looks_back`: a table
- module `paths::nameless`: a table
- macro `paths::nothing`: not available: scripts only get functions
- module `paths::one_item_twice`: a table
- module `paths::one_item_twice::first`: a table
- function `paths::one_item_twice::same`: offered as `() -> ()`
- module `paths::one_item_twice::second`: a table
- module `paths::primitive`: a table
- primitive type `paths::primitive::bool`: a table
- associated function `paths::primitive::bool::count`: offered as `() -> u32`
- associated function `paths::primitive::bool::count_below`: offered as `() -> u32`
- method `paths::primitive::bool::ok_or`: not available: it fails with `f64`, which is no `Error`
- method `paths::primitive::bool::ok_or_else`: not available: none of these holds: `f64: FnOnce()`, `&str: FnOnce()`
- method `paths::primitive::bool::then`: not available: none of these holds: `f64: FnOnce()`, `&str: FnOnce()`
- method `paths::primitive::bool::then_some`: offered as `(bool, f64) -> Option<f64>` or `(bool, &str) -> Option<&str>`
- method `paths::primitive::bool::toggle`: not available: it takes `&mut bool`
- module `paths::private_loop`: a table
- function `paths::reachable`: offered as `() -> ()`
- module `paths::refused_twice`: a table
- module `paths::refused_twice::by_another_name`: a table
- function `paths::refused_twice::by_another_name::one`: offered as `() -> ()`
- module `paths::refused_twice::by_its_name`: a table
- function `paths::refused_twice::by_its_name::other`: offered as `() -> ()`
- module `paths::renamed`: a table
- module `paths::stability`: a table
- struct `paths::stability::Cursor`: a table
- associated function `paths::stability::Cursor::as_unstable_as_the_block`: not available: it is not in stable Rust (`insides`)
- associated function `paths::stability::Cursor::count`: offered as `() -> u32`
- method `paths::stability::Cursor::method`: offered as `(&paths::stability::Cursor) -> ()`
- method `paths::stability::Cursor::method_as_unstable_as_the_block`: not available: it is not in stable Rust (`insides`)
- module `paths::stability::area`: not available: it is not in stable Rust (`insides`)
- function `paths::stability::area`: offered as `() -> ()`
- function `paths::stability::arrives`: offered as `() -> ()`
- module `paths::stability::one`: not available: it is not in stable Rust (`one`)
- struct `paths::stability::one::Object`: not available: it is not in stable Rust (`one`)
- function `paths::stability::one::function`: not available: it is not in stable Rust (`one`)
- function `paths::stability::renamed`: offered as `(&str) -> String`
- module `paths::stability::two`: not available: it is not in stable Rust (`two`)
- module `paths::text`: a table
- type alias `paths::text::ByteVoice`: a table
- associated function `paths::text::ByteVoice::is_low`: not available: it is not in stable Rust (`whisper`)
- associated function `paths::text::ByteVoice::size`: offered as `() -> f64`
- function `paths::text::whisper`: not available: it is not in stable Rust (`whisper`)
- module `paths::twice`: a table
- module `paths::twice::first`: a table
- function `paths::twice::first::function`: offered as `() -> ()`, which a script writes as `["function"]`
- module `paths::twice::first::module`: a table
- function `paths::twice::first::module::in_first`: offered as `() -> ()`
- module `paths::twice::renamed`: a table
- function `paths::twice::renamed::in_second`: offered as `() -> ()`
- module `paths::twice::second`: a table
- function `paths::twice::second::function`: offered as `() -> ()`, which a script writes as `["function"]`
- module `paths::twice_in_one_namespace`: a table
- struct `paths::twice_in_one_namespace::Shape`: a table
- associated function `paths::twice_in_one_namespace::Shape::count`: offered as `() -> u32`
- function `paths::twice_in_one_namespace::also_a_macro`: offered as `() -> ()`
- function `paths::twice_in_one_namespace::name`: offered as `() -> ()`
- module `paths::two_names`: a table
- module `paths::two_names::a`: a table
- function `paths::two_names::a::inside`: offered as `() -> ()`
- module `paths::two_names::longer`: a table
- module `paths::variant_of_a_nameless_type`: a table
- variant `paths::variant_of_a_nameless_type::Square`: not available: scripts only get functions
- field `paths::variant_of_a_nameless_type::Square::side`: not available: scripts only get functions
- crate `paths::whole_crate`: a table
- module `paths::whole_crate::bool`: a table
