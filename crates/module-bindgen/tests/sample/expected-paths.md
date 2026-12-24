# What scripts get of `paths`

| listed below | offered | not available yet | not available |
|---|---|---|---|
| all | 117 | 90 | 30 |
| associated constant | 0 | 3 | 0 |
| associated type | 0 | 2 | 0 |
| constant | 0 | 1 | 0 |
| crate | 0 | 2 | 0 |
| enum | 0 | 5 | 0 |
| field | 0 | 13 | 0 |
| function | 54 | 29 | 18 |
| macro | 0 | 0 | 1 |
| module | 58 | 3 | 6 |
| primitive type | 2 | 0 | 0 |
| re-export | 0 | 10 | 3 |
| struct | 3 | 12 | 2 |
| trait | 0 | 1 | 0 |
| type alias | 0 | 1 | 0 |
| union | 0 | 1 | 0 |
| variant | 0 | 7 | 0 |

An item has one line for each different answer that its paths have. Paths that do not work are only listed if none does. Different items with the same path have a line each, even if the lines are the same.
Implementations of traits are not listed. What they give to a type is not available yet.
Not listed, because rustdoc does not tell about it: what is `#[doc(hidden)]`, methods in `impl dyn Trait`, and what a crate adds to slices, arrays, references and raw pointers of another one.

| not available, because | listed |
|---|---|
| it is not in stable Rust | 17 |
| rustc refuses it | 8 |
| it is unsafe | 3 |
| it is a macro, which only Rust source can use | 2 |

| not available yet, because | listed | for no other reason |
|---|---|---|
| it is or uses a Rust object | 41 | 31 |
| the compiled crate does not have it, as on another system or without a feature | 25 | 9 |
| rustdoc's JSON, as it was given, says too little about it | 13 | 13 |
| another item has the same path | 10 | 10 |
| it is or uses a trait | 5 | 3 |
| it uses a `bool` | 5 | 0 |
| it is a constant or a static | 4 | 1 |
| it holds or returns a value of any type | 3 | 0 |
| it takes or returns a function | 2 | 0 |
| it uses an `Option` | 2 | 0 |
| it fails with a type that does not always implement `Error` | 2 | 0 |
| it uses a reference to a plain value, or one that can change it | 1 | 0 |
| it uses a slice or an array | 1 | 0 |
| it is another name for a type | 1 | 1 |

## Every public item

- primitive type `array`: offered
- function `array::length_of_an_array`: not available yet: it holds or returns a value of any type, and it uses a slice or an array
- function `array::length_of_every_array`: not available: rustc refuses it: cannot find module or crate `array` in this scope
- module `paths`: offered; also `paths::itself`
- enum `paths::Direction`: not available yet: it is or uses a Rust object
- variant `paths::Direction::Up`: not available yet: it is or uses a Rust object; also `paths::directions::Up`
- field `paths::Direction::Up::steps`: not available yet: it is or uses a Rust object
- module `paths::condition_of_the_item`: offered
- function `paths::condition_of_the_item::function` (only on `windows`): offered as `() -> ()`, which a script writes as `["function"]`
- crate `paths::core`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `paths::directions`: offered
- module `paths::either_way`: offered
- function `paths::either_way::same` (only on `windows`): offered as `() -> ()`
- module `paths::features`: offered
- struct `paths::features::Always`: offered
- associated constant `paths::features::Always::IS_OFF`: not available yet: it is a constant or a static, and the compiled crate does not have it, as on another system or without a feature
- function `paths::features::Always::is_off`: not available yet: the compiled crate does not have it, as on another system or without a feature
- function `paths::features::Always::is_off_and_a_method`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- function `paths::features::Always::is_on` (only on `feature = "on"` and `windows`): offered as `() -> ()`
- trait `paths::features::AlwaysATrait`: not available yet: it is or uses a trait
- associated constant `paths::features::AlwaysATrait::IS_OFF`: not available yet: it is a constant or a static, and the compiled crate does not have it, as on another system or without a feature
- associated constant `paths::features::AlwaysATrait::IS_ON`: not available yet: it is a constant or a static
- associated type `paths::features::AlwaysATrait::IsOff`: not available yet: it is or uses a trait, and the compiled crate does not have it, as on another system or without a feature
- associated type `paths::features::AlwaysATrait::IsOn`: not available yet: it is or uses a trait
- function `paths::features::AlwaysATrait::is_off`: not available yet: it is or uses a trait, and the compiled crate does not have it, as on another system or without a feature
- function `paths::features::AlwaysATrait::is_on`: not available yet: it is or uses a trait
- enum `paths::features::EnumOrFunction`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- function `paths::features::EnumOrFunction`: offered as `() -> ()`
- struct `paths::features::Guarded`: not available yet: it is or uses a Rust object
- function `paths::features::Guarded::is_private`: not available: rustc refuses it: associated function `is_private` is private
- enum `paths::features::InAVariant`: not available yet: it is or uses a Rust object
- variant `paths::features::InAVariant::Fields`: not available yet: it is or uses a Rust object
- field `paths::features::InAVariant::Fields::is_off`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- field `paths::features::InAVariant::Fields::is_on`: not available yet: it is or uses a Rust object
- variant `paths::features::InAVariant::IsOff`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- field `paths::features::InAVariant::IsOff::inside`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- union `paths::features::OneField`: not available yet: it is or uses a Rust object
- field `paths::features::OneField::is_off`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- field `paths::features::OneField::is_on`: not available yet: it is or uses a Rust object
- struct `paths::features::TypeOrFunction`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- function `paths::features::TypeOrFunction`: offered as `() -> ()`
- struct `paths::features::WithFields`: not available yet: it is or uses a Rust object
- field `paths::features::WithFields::is_off`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- field `paths::features::WithFields::is_on`: not available yet: it is or uses a Rust object
- struct `paths::features::WithNumbers`: not available yet: it is or uses a Rust object
- field `paths::features::WithNumbers::0`: not available yet: it is or uses a Rust object
- field `paths::features::WithNumbers::1`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- function `paths::features::condition_that_rustc_cannot_read` (only on `1.0.0`): offered as `() -> ()`
- function `paths::features::is_off` (only on `feature = "off"`): not available yet: the compiled crate does not have it, as on another system or without a feature
- function `paths::features::is_off_and_fails_with_a_text`: not available yet: it fails with a type that does not always implement `Error`, and the compiled crate does not have it, as on another system or without a feature
- function `paths::features::is_on` (only on `feature = "on"`): offered as `() -> ()`
- module `paths::features::module_or_constant`: offered
- constant `paths::features::module_or_constant`: not available yet: it is a constant or a static, and the compiled crate does not have it, as on another system or without a feature
- module `paths::features::module_or_function`: not available yet: the compiled crate does not have it, as on another system or without a feature
- function `paths::features::module_or_function`: offered as `() -> ()`
- function `paths::features::module_or_function::inside`: not available yet: the compiled crate does not have it, as on another system or without a feature
- module `paths::features::module_that_is_off`: not available yet: the compiled crate does not have it, as on another system or without a feature
- struct `paths::features::module_that_is_off::Object`: not available yet: it is or uses a Rust object, and the compiled crate does not have it, as on another system or without a feature
- function `paths::features::module_that_is_off::inside`: not available yet: the compiled crate does not have it, as on another system or without a feature
- function `paths::features::module_that_is_off::unsafe_function`: not available: it is unsafe
- module `paths::features::name`: offered
- function `paths::features::name`: not available yet: the compiled crate does not have it, as on another system or without a feature
- module `paths::function_and_table`: offered
- struct `paths::function_and_table::Type`: not available yet: it is or uses a Rust object
- function `paths::function_and_table::Type`: not available yet: another item has the same path
- field `paths::function_and_table::Type::value`: not available yet: it is or uses a Rust object
- module `paths::function_and_table::functions`: offered
- function `paths::function_and_table::functions::Type`: offered as `() -> ()`
- function `paths::function_and_table::functions::name`: offered as `() -> ()`
- module `paths::function_and_table::name`: offered
- function `paths::function_and_table::name`: not available yet: another item has the same path
- function `paths::function_and_table::name::inside`: offered as `() -> ()`
- module `paths::glob_back`: offered
- function `paths::glob_back::around`: offered as `() -> ()`; also `paths::glob_back::inner::around`
- module `paths::glob_back::inner`: offered; also `paths::glob_back::inner::inner`
- function `paths::glob_back::inside`: offered as `() -> ()`; also `paths::glob_back::inner::inside`
- module `paths::hidden_by_constructors`: offered
- variant `paths::hidden_by_constructors::Circle`: not available yet: it is or uses a Rust object; also `paths::hidden_by_constructors::Shape::Circle`
- variant `paths::hidden_by_constructors::Cube`: not available yet: it is or uses a Rust object; also `paths::hidden_by_constructors::Shape::Cube`
- function `paths::hidden_by_constructors::Cube`: not available yet: another item has the same path
- enum `paths::hidden_by_constructors::Shape`: not available yet: it is or uses a Rust object
- variant `paths::hidden_by_constructors::Square`: not available yet: it is or uses a Rust object; also `paths::hidden_by_constructors::Shape::Square`
- field `paths::hidden_by_constructors::Square::0`: not available yet: it is or uses a Rust object
- struct `paths::hidden_by_constructors::Unfinished`: not available yet: it is or uses a Rust object; also `paths::text::Unfinished`
- function `paths::hidden_by_constructors::Unfinished`: not available yet: another item has the same path
- struct `paths::hidden_by_constructors::Voice`: not available yet: it is or uses a Rust object; also `paths::text::Voice`
- function `paths::hidden_by_constructors::Voice`: not available yet: another item has the same path
- function `paths::hidden_by_constructors::Voice::is_low`: not available: it is not in stable Rust (`whisper`)
- function `paths::hidden_by_constructors::Voice::is_low`: not available: it is not in stable Rust (`whisper`)
- struct `paths::hidden_by_constructors::braces`: not available yet: it is or uses a Rust object
- function `paths::hidden_by_constructors::braces`: not available yet: another item has the same path
- module `paths::hidden_by_constructors::functions`: offered
- function `paths::hidden_by_constructors::functions::Circle`: offered as `() -> ()`
- function `paths::hidden_by_constructors::functions::Cube`: offered as `() -> ()`
- function `paths::hidden_by_constructors::functions::Square`: offered as `() -> ()`
- function `paths::hidden_by_constructors::functions::Unfinished`: offered as `() -> ()`
- function `paths::hidden_by_constructors::functions::Voice`: offered as `() -> ()`
- function `paths::hidden_by_constructors::functions::braces`: offered as `() -> ()`
- function `paths::hidden_by_constructors::functions::tuple`: offered as `() -> ()`
- function `paths::hidden_by_constructors::functions::unit`: offered as `() -> ()`
- struct `paths::hidden_by_constructors::tuple`: not available yet: it is or uses a Rust object
- field `paths::hidden_by_constructors::tuple::0`: not available yet: it is or uses a Rust object
- struct `paths::hidden_by_constructors::unit`: not available yet: it is or uses a Rust object
- module `paths::hidden_by_private`: offered
- module `paths::hidden_by_private::functions`: offered
- module `paths::hidden_by_private::functions::only_a_module`: offered
- function `paths::hidden_by_private::functions::only_a_module`: not available yet: another item has the same path
- function `paths::hidden_by_private::functions::private`: offered as `() -> ()`
- function `paths::hidden_by_private::functions::private_use`: offered as `() -> ()`
- function `paths::hidden_by_private::only_a_module`: offered as `() -> ()`
- module `paths::hidden_by_public`: offered
- module `paths::hidden_by_public::functions`: offered
- function `paths::hidden_by_public::functions::name`: offered as `() -> ()`
- function `paths::hidden_by_public::name`: offered as `() -> ()`
- module `paths::insides`: not available: it is not in stable Rust (`insides`); also `paths::whole_crate::insides`
- function `paths::insides::generic_let_through`: not available: it is unsafe
- function `paths::insides::hidden_away`: not available: it is not in stable Rust (`insides`)
- function `paths::insides::let_through`: not available: it is unsafe
- module `paths::late_way`: offered
- function `paths::late_way::same`: offered as `() -> ()`
- module `paths::like_a_method`: offered
- function `paths::like_a_method::count`: offered as `(u32) -> ()`; also `paths::whole_crate::bool::count`
- module `paths::looks_back`: offered; also `paths::private_loop::looks_back`
- module `paths::nameless`: offered
- macro `paths::nothing`: not available: it is a macro, which only Rust source can use
- module `paths::one_item_twice`: offered
- module `paths::one_item_twice::first`: offered
- function `paths::one_item_twice::same`: offered as `() -> ()`; also `paths::one_item_twice::first::same`; also `paths::one_item_twice::second::same`
- module `paths::one_item_twice::second`: offered
- module `paths::primitive`: offered; also `paths::whole_crate::primitive`
- primitive type `paths::primitive::bool`: offered; also `paths::renamed_primitives::flag`; also `paths::renamed_primitives::truth`
- function `paths::primitive::bool::count`: offered as `() -> u32`
- function `paths::primitive::bool::count_below`: offered as `() -> u32`
- function `paths::primitive::bool::ok_or`: not available yet: it uses a `bool`, and it fails with a type that does not always implement `Error`
- function `paths::primitive::bool::ok_or_else`: not available yet: it holds or returns a value of any type, and it takes or returns a function, and it uses a `bool`
- function `paths::primitive::bool::then`: not available yet: it holds or returns a value of any type, and it takes or returns a function, and it uses an `Option`, and it uses a `bool`
- function `paths::primitive::bool::then_some`: not available yet: it uses an `Option`, and it uses a `bool`
- function `paths::primitive::bool::toggle`: not available yet: it uses a reference to a plain value, or one that can change it, and it uses a `bool`
- module `paths::private_loop`: offered; also `paths::looks_back::private_loop`
- function `paths::reachable`: offered as `() -> ()`; also `paths::renamed::end`, which a script writes as `["end"]`; also `paths::renamed::nought`
- module `paths::refused_twice`: offered
- module `paths::refused_twice::by_another_name`: offered
- function `paths::refused_twice::by_another_name::one`: offered as `() -> ()`
- function `paths::refused_twice::by_another_name::other`: not available: rustc refuses it: `other` is ambiguous
- module `paths::refused_twice::by_its_name`: offered
- function `paths::refused_twice::by_its_name::one`: not available: rustc refuses it: `one` is ambiguous
- function `paths::refused_twice::by_its_name::other`: offered as `() -> ()`
- module `paths::renamed`: offered
- module `paths::renamed::other_crate` (only on `feature = "off"`): offered
- module `paths::renamed_primitives`: offered
- re-export `paths::renamed_primitives::not_bool`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `paths::stability`: offered; also `paths::whole_crate::stability`
- struct `paths::stability::Cursor`: offered
- function `paths::stability::Cursor::as_unstable_as_the_block`: not available: it is not in stable Rust (`insides`)
- function `paths::stability::Cursor::count`: offered as `() -> u32`
- function `paths::stability::Cursor::method`: not available yet: it is or uses a Rust object
- function `paths::stability::Cursor::method_as_unstable_as_the_block`: not available: it is not in stable Rust (`insides`)
- module `paths::stability::area`: not available: it is not in stable Rust (`insides`)
- function `paths::stability::area`: offered as `() -> ()`
- function `paths::stability::arrives`: offered as `() -> ()`
- function `paths::stability::found_once`: not available yet: the compiled crate does not have it, as on another system or without a feature
- function `paths::stability::nowhere`: not available: it is not in stable Rust (`insides`)
- function `paths::stability::nowhere_either`: not available yet: the compiled crate does not have it, as on another system or without a feature
- module `paths::stability::one`: not available: it is not in stable Rust (`one`)
- struct `paths::stability::one::Object`: not available: it is not in stable Rust (`one`)
- function `paths::stability::one::function`: not available: it is not in stable Rust (`one`)
- function `paths::stability::renamed`: offered as `(&str) -> String`; also `paths::text::shout`
- module `paths::stability::somewhere`: not available: it is not in stable Rust (`insides`)
- function `paths::stability::somewhere::found_once`: not available: it is not in stable Rust (`insides`)
- module `paths::stability::two`: not available: it is not in stable Rust (`two`)
- struct `paths::stability::two::Object`: not available: it is not in stable Rust (`two`)
- function `paths::stability::two::function`: not available: it is not in stable Rust (`two`)
- re-export `paths::swap`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `paths::text`: offered; also `paths::whole_crate::text`
- function `paths::text::whisper`: not available: it is not in stable Rust (`whisper`)
- module `paths::twice`: offered
- module `paths::twice::first`: offered
- function `paths::twice::first::function`: offered as `() -> ()`, which a script writes as `["function"]`
- module `paths::twice::first::module`: offered
- function `paths::twice::first::module::in_first`: offered as `() -> ()`
- module `paths::twice::renamed`: offered; also `paths::twice::second::module`; also `paths::twice::second::renamed`
- function `paths::twice::renamed::in_second`: offered as `() -> ()`
- module `paths::twice::second`: offered
- function `paths::twice::second::function`: offered as `() -> ()`, which a script writes as `["function"]`
- module `paths::twice_in_one_namespace`: offered
- struct `paths::twice_in_one_namespace::Shape`: offered
- function `paths::twice_in_one_namespace::Shape`: not available: rustc refuses it: `Shape` is ambiguous
- function `paths::twice_in_one_namespace::Shape::count`: offered as `() -> u32`
- re-export `paths::twice_in_one_namespace::also_a_macro`: not available: rustc refuses it: `also_a_macro` is ambiguous
- re-export `paths::twice_in_one_namespace::also_a_macro`: not available: rustc refuses it: `also_a_macro` is ambiguous
- function `paths::twice_in_one_namespace::also_a_macro`: offered as `() -> ()`
- module `paths::twice_in_one_namespace::name`: not available: rustc refuses it: `name` is ambiguous
- function `paths::twice_in_one_namespace::name`: offered as `() -> ()`
- module `paths::two_names`: offered
- module `paths::two_names::a`: offered; also `paths::two_names::b`; also `paths::two_names::longer::module`
- function `paths::two_names::a::inside`: offered as `() -> ()`
- module `paths::two_names::longer`: offered
- module `paths::unresolved`: offered
- module `paths::unresolved::glob`: offered
- re-export `paths::unresolved::glob::*`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `paths::unresolved::glob::local`: offered, which a script writes as `["local"]`
- function `paths::unresolved::glob::local::align_of`: offered as `() -> ()`
- function `paths::unresolved::glob::other`: offered as `() -> ()`; also `paths::unresolved::glob::local::other`
- module `paths::unresolved::name`: offered
- re-export `paths::unresolved::name::fs`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `paths::unresolved::name::fs`: not available yet: another item has the same path
- module `paths::unresolved::name::local`: offered, which a script writes as `["local"]`
- function `paths::unresolved::name::local::fs`: offered as `() -> ()`
- function `paths::unresolved::name::local::swap`: offered as `() -> ()`
- re-export `paths::unresolved::name::swap`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `paths::unresolved::of_any_kind`: offered
- module `paths::unresolved::of_any_kind::local`: offered, which a script writes as `["local"]`
- module `paths::unresolved::of_any_kind::name`: offered; also `paths::unresolved::of_any_kind::local::name`
- re-export `paths::unresolved::of_any_kind::name`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `paths::unresolved::of_any_kind::name::inside`: offered as `() -> ()`
- module `paths::unresolved::of_the_same_name`: offered
- re-export `paths::unresolved::of_the_same_name::Type`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `paths::unresolved::of_the_same_name::Type`: not available yet: another item has the same path
- module `paths::unresolved::of_the_same_name::local`: offered, which a script writes as `["local"]`
- function `paths::unresolved::of_the_same_name::local::Type`: offered as `() -> ()`
- function `paths::unresolved::of_the_same_name::local::name`: offered as `() -> ()`
- re-export `paths::unresolved::of_the_same_name::name`: not available yet: rustdoc's JSON, as it was given, says too little about it
- function `paths::unresolved::of_the_same_name::name`: not available yet: another item has the same path
- re-export `paths::unresolved::println`: not available: it is a macro, which only Rust source can use
- module `paths::unresolved::without_contents`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `paths::versions`: offered
- function `paths::versions::capacity`: offered as `() -> u32`; also `paths::renamed::other_crate::capacity` (only on `feature = "off"`)
- re-export `paths::versions::new_price`: not available yet: rustdoc's JSON, as it was given, says too little about it
- re-export `paths::versions::old_price`: not available yet: rustdoc's JSON, as it was given, says too little about it
- crate `paths::versions::old_version`: not available yet: rustdoc's JSON, as it was given, says too little about it
- module `paths::whole_crate`: offered; also `paths::renamed::used_crate`
- struct `paths::whole_crate::Failure`: not available yet: it is or uses a Rust object
- function `paths::whole_crate::Failure::kind`: not available yet: it is or uses a Rust object
- enum `paths::whole_crate::Kind`: not available yet: it is or uses a Rust object
- variant `paths::whole_crate::Kind::Broken`: not available yet: it is or uses a Rust object
- type alias `paths::whole_crate::Outcome`: not available yet: it is another name for a type
- module `paths::whole_crate::bool`: offered
