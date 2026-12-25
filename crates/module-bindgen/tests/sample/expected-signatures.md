# What scripts get of `signatures`

| listed below | offered | not available |
|---|---|---|
| all | 103 | 105 |
| associated constant | 0 | 2 |
| associated function | 7 | 5 |
| associated type | 0 | 6 |
| constant | 0 | 1 |
| crate | 1 | 0 |
| enum | 3 | 0 |
| field | 0 | 7 |
| function | 56 | 51 |
| method | 0 | 15 |
| module | 9 | 0 |
| static | 0 | 3 |
| struct | 24 | 0 |
| trait | 0 | 8 |
| type alias | 1 | 3 |
| union | 2 | 0 |
| variant | 0 | 4 |

## Every public item

- crate `signatures`: a table
- module `signatures::chosen`: a table
- trait `signatures::chosen::Contains`: not available: scripts only get functions
- associated type `signatures::chosen::Contains::Item`: not available: scripts only get functions
- trait `signatures::chosen::Counted`: not available: scripts only get functions
- associated type `signatures::chosen::Counted::Count`: not available: scripts only get functions
- struct `signatures::chosen::Holder`: a table
- associated function `signatures::chosen::Holder::look_at`: offered as `(f64) -> ()` or `(&str) -> ()`
- trait `signatures::chosen::Maker`: not available: scripts only get functions
- associated type `signatures::chosen::Maker::Made`: not available: scripts only get functions
- struct `signatures::chosen::OfSize`: a table
- associated function `signatures::chosen::OfSize::size`: not available: nothing in a call tells rustc its const parameter `N`
- trait `signatures::chosen::Same`: not available: scripts only get functions
- associated type `signatures::chosen::Same::Out`: not available: scripts only get functions
- struct `signatures::chosen::Two`: a table
- associated function `signatures::chosen::Two::count`: not available: rustc refuses it: multiple applicable items in scope
- associated function `signatures::chosen::Two::count`: not available: rustc refuses it: multiple applicable items in scope
- type alias `signatures::chosen::TwoOfBytes`: a table
- associated function `signatures::chosen::TwoOfBytes::count`: offered as `() -> u32`
- function `signatures::chosen::and_a_text_for_ever`: not available: a call does not meet its conditions for lifetimes
- function `signatures::chosen::as_an_error`: not available: it fails with `f64`, which is no `Error`
- function `signatures::chosen::behind_a_reference`: not available: `str: Sized` does not hold
- function `signatures::chosen::both`: offered as `(f64) -> ()` or `(&str) -> ()`
- function `signatures::chosen::callback`: not available: none of these holds: `f64: Fn(u32)`, `&str: Fn(u32)`
- function `signatures::chosen::callback_for_any_text`: not available: none of these holds: `for<'a> f64: Fn(&'a str)`, `for<'a> &str: Fn(&'a str)`
- function `signatures::chosen::in_an_option`: not available: it gives `Option<(f64, [f64; 0])>`
- function `signatures::chosen::inferred`: offered as `(f64) -> f64` or `(&str) -> f64`
- function `signatures::chosen::known_later`: offered as `(f64, f64) -> ()` or `(u32, &str) -> ()`
- function `signatures::chosen::known_later_inside_an_option`: offered as `(u8, f64) -> ()` or `(u16, &str) -> ()`
- function `signatures::chosen::maker_first`: not available: none of these holds: `f64: Maker`, `&str: Maker`
- function `signatures::chosen::maker_last`: not available: none of these holds: `f64: Maker`, `&str: Maker`
- function `signatures::chosen::names_a_type`: not available: nothing in a call tells rustc its type parameter `T`
- function `signatures::chosen::never_holds`: not available: `for<'a> BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, BTreeMap<String, &'a str>>>>>>>>>: Copy` does not hold
- function `signatures::chosen::none`: not available: none of these holds: `f64: IntoIterator`, `&str: IntoIterator`
- function `signatures::chosen::not_inferred`: not available: nothing in a call tells rustc its type parameter `T`
- function `signatures::chosen::number`: offered as `(f64) -> f64`
- function `signatures::chosen::one_of_each`: offered as `(f64, &str) -> ()`
- function `signatures::chosen::text`: offered as `(&str) -> ()`
- function `signatures::chosen::text_behind_a_reference`: offered as `(&str) -> usize`
- function `signatures::chosen::times`: not available: nothing in a call tells rustc its type parameter `U`
- function `signatures::chosen::twice`: offered as `(f64, f64) -> f64` or `(&str, &str) -> &str`
- function `signatures::chosen::two`: offered as `(f64, f64) -> f64, or the error 'http_parse_error'` or `(f64, &str) -> f64, or the error 'http_parse_error'` or `(&str, f64) -> &str, or the error 'http_parse_error'` or `(&str, &str) -> &str, or the error 'http_parse_error'`
- module `signatures::errors`: a table
- trait `signatures::errors::Find`: not available: scripts only get functions
- associated type `signatures::errors::Find::Error`: not available: scripts only get functions
- method `signatures::errors::Find::find`: not available: it belongs to a trait
- struct `signatures::errors::HTTPParseError`: a table
- struct `signatures::errors::HTTP_Error`: a table
- trait `signatures::errors::HasKind`: not available: scripts only get functions
- method `signatures::errors::HasKind::kind`: not available: it belongs to a trait
- struct `signatures::errors::KindAsNumber`: a table
- method `signatures::errors::KindAsNumber::kind`: not available: it takes `&KindAsNumber`
- struct `signatures::errors::KindAsObject`: a table
- method `signatures::errors::KindAsObject::kind`: not available: it takes `&KindAsObject`
- struct `signatures::errors::KindAsText`: a table
- method `signatures::errors::KindAsText::kind`: not available: it takes `&KindAsText`
- struct `signatures::errors::KindForOne`: a table
- field `signatures::errors::KindForOne::0`: not available: scripts only get functions
- method `signatures::errors::KindForOne::kind`: not available: it takes `&KindForOne<u8>`
- struct `signatures::errors::KindOfABox`: a table
- method `signatures::errors::KindOfABox::kind`: not available: it takes `Box<KindOfABox>`
- struct `signatures::errors::KindOfItsOwn`: a table
- struct `signatures::errors::KindOfMore`: a table
- method `signatures::errors::KindOfMore::kind`: not available: it takes `&KindOfMore`
- struct `signatures::errors::KindOfTrait`: a table
- struct `signatures::errors::KindOrNone`: a table
- method `signatures::errors::KindOrNone::kind`: not available: it takes `&KindOrNone`
- struct `signatures::errors::KindThatChanges`: a table
- method `signatures::errors::KindThatChanges::kind`: not available: it takes `&mut KindThatChanges`
- struct `signatures::errors::KindWithWords`: a table
- method `signatures::errors::KindWithWords::kind`: not available: it takes `&KindWithWords`
- struct `signatures::errors::KindWithoutDebug`: a table
- method `signatures::errors::KindWithoutDebug::kind`: not available: it takes `&KindWithoutDebug`
- type alias `signatures::errors::Outcome`: not available: scripts only get functions
- struct `signatures::errors::Unprintable`: a table
- enum `signatures::errors::Words`: a table
- variant `signatures::errors::Words::Broken`: not available: scripts only get functions
- struct `signatures::errors::__`: a table
- function `signatures::errors::borrowed`: offered as `() -> (), or the error 'http_parse_error'`
- function `signatures::errors::default_of_an_alias`: offered as `() -> u32, or the error 'http_parse_error'`
- function `signatures::errors::kind_as_number`: offered as `() -> (), or an error by its kind, else 'kind_as_number'`
- function `signatures::errors::kind_as_object`: offered as `() -> (), or an error by its kind, else 'kind_as_object'`
- function `signatures::errors::kind_as_text`: offered as `() -> (), or an error by its kind, else 'kind_as_text'`
- function `signatures::errors::kind_for_another_type`: offered as `() -> (), or the error 'kind_for_one'`
- function `signatures::errors::kind_of_a_box`: offered as `() -> (), or the error 'kind_of_a_box'`
- function `signatures::errors::kind_of_a_trait`: offered as `() -> (), or the error 'kind_of_trait'`
- function `signatures::errors::kind_of_another_crate`: offered as `() -> (), or an error by its kind, else 'error'`
- function `signatures::errors::kind_that_can_be_missing`: offered as `() -> (), or an error by its kind, else 'kind_or_none'`
- function `signatures::errors::kind_that_changes_it`: offered as `() -> (), or an error by its kind, else 'kind_that_changes'`
- function `signatures::errors::kind_that_is_private`: offered as `() -> (), or the error 'kind_of_its_own'`
- function `signatures::errors::kind_that_needs_more`: offered as `() -> (), or the error 'kind_of_more'`
- function `signatures::errors::kind_that_nothing_prints`: offered as `() -> (), or the error 'kind_without_debug'`
- function `signatures::errors::kind_with_words_of_its_own`: offered as `() -> (), or an error by its kind, else 'kind_with_words'`
- function `signatures::errors::later`: offered as `(&str) -> u32, or the error 'http_parse_error'`
- function `signatures::errors::name_of_the_type`: offered as `(&str) -> u32, or the error 'http_parse_error'`
- function `signatures::errors::name_with_a_line`: offered as `() -> (), or the error 'http_error'`
- function `signatures::errors::name_without_a_letter`: offered as `() -> (), or the error 'error'`
- function `signatures::errors::never`: offered as `() -> u32, or the error 'error'`
- function `signatures::errors::one_for_each_type`: offered as `(f64) -> u32, or the error 'http_parse_error'` or `(&str) -> u32, or an error by its kind, else 'kind_as_text'`
- function `signatures::errors::only_fails`: offered as `() -> (), or the error 'http_parse_error'`
- function `signatures::errors::some_error`: offered as `() -> (), or the error 'error'`
- module `signatures::kept`: a table
- struct `signatures::kept::Borrows`: a table
- associated function `signatures::kept::Borrows::needs_a_rare_number`: not available: `&u8: Rare` does not hold
- associated function `signatures::kept::Borrows::needs_every_text`: not available: a call does not meet its conditions for lifetimes
- trait `signatures::kept::Rare`: not available: scripts only get functions
- function `signatures::kept::text`: not available: a call does not meet its conditions for lifetimes
- function `signatures::kept::value`: offered as `(f64) -> ()`
- module `signatures::never`: a table
- static `signatures::never::CHANGES`: not available: scripts only get functions
- static `signatures::never::UNKNOWN`: not available: scripts only get functions
- function `signatures::never::any_number_of_arguments`: not available: it takes any number of arguments, as in C
- function `signatures::never::every_processor`: not available: only code with the same `#[target_feature]` can call it safely
- function `signatures::never::no_value`: not available: it takes `!`
- function `signatures::never::pointer`: not available: it takes `*const u8`
- function `signatures::never::special_processor`: not available: only code with the same `#[target_feature]` can call it safely
- function `signatures::never::unsafe_function`: not available: it is unsafe
- module `signatures::not_yet`: a table
- type alias `signatures::not_yet::Alias`: not available: scripts only get functions
- constant `signatures::not_yet::CONSTANT`: not available: scripts only get functions
- enum `signatures::not_yet::Choice`: a table
- variant `signatures::not_yet::Choice::Holds`: not available: it gives `Choice`
- field `signatures::not_yet::Choice::Holds::0`: not available: scripts only get functions
- variant `signatures::not_yet::Choice::Names`: not available: scripts only get functions
- field `signatures::not_yet::Choice::Names::field`: not available: scripts only get functions
- variant `signatures::not_yet::Choice::Unit`: not available: scripts only get functions
- struct `signatures::not_yet::Object`: a table
- associated constant `signatures::not_yet::Object::FOR_16_BITS`: not available: scripts only get functions
- method `signatures::not_yet::Object::consumed`: not available: it takes `Object`
- field `signatures::not_yet::Object::field`: not available: scripts only get functions
- union `signatures::not_yet::Overlap`: a table
- field `signatures::not_yet::Overlap::whole`: not available: scripts only get functions
- static `signatures::not_yet::STATIC`: not available: scripts only get functions
- trait `signatures::not_yet::Trait`: not available: scripts only get functions
- associated constant `signatures::not_yet::Trait::CONSTANT`: not available: scripts only get functions
- associated type `signatures::not_yet::Trait::Type`: not available: scripts only get functions
- method `signatures::not_yet::Trait::method`: not available: it belongs to a trait
- function `signatures::not_yet::any_error`: not available: it fails with `Box<dyn std::error::Error>`, which is no `Error`
- function `signatures::not_yet::any_value`: not available: it takes `Vec<T>`
- function `signatures::not_yet::any_value_as_result`: not available: it gives `Option<T>`
- function `signatures::not_yet::any_value_to_change`: not available: it takes `&mut T`
- function `signatures::not_yet::array`: not available: it takes `[u8; 4]`
- function `signatures::not_yet::associated`: not available: `str: Sized` does not hold
- function `signatures::not_yet::associated_error`: not available: nothing in a call tells rustc its type parameter `T`
- function `signatures::not_yet::borrows_a_text_twice`: not available: it takes `&&str`
- function `signatures::not_yet::borrows_an_owned_text`: not available: it takes `&String`
- function `signatures::not_yet::callback_object`: not available: it takes `&mut dyn FnMut(u32)`
- function `signatures::not_yet::callback_pointer`: not available: it takes `fn()`
- function `signatures::not_yet::changes_a_number`: not available: it takes `&mut u32`
- function `signatures::not_yet::changes_a_text`: not available: it takes `&mut str`
- function `signatures::not_yet::character`: not available: it takes `char`
- function `signatures::not_yet::implementor`: not available: it gives `impl Copy`
- function `signatures::not_yet::later_object`: not available: it gives `Object`
- function `signatures::not_yet::later_with`: not available: it is async, and its caller chooses types
- function `signatures::not_yet::many`: not available: it takes more arguments than `luau-vm` passes
- function `signatures::not_yet::nested`: not available: it takes `Result<u32, u32>`
- function `signatures::not_yet::nothing_as_error`: not available: it fails with `()`, which is no `Error`
- function `signatures::not_yet::nothing_or_nothing`: not available: it gives `Option<()>`
- function `signatures::not_yet::object_as_error`: not available: it fails with `Object`, which is no `Error`
- function `signatures::not_yet::owned`: not available: it takes `String`
- function `signatures::not_yet::paths`: not available: it takes `&Path`
- function `signatures::not_yet::private_type`: not available: it takes `not_yet::Hidden`
- module `signatures::not_yet::shared`: a table
- function `signatures::not_yet::shared`: not available: a module or a type has the same path
- function `signatures::not_yet::slice`: not available: it takes `&[u32]`
- function `signatures::not_yet::small`: not available: it takes `f32`
- function `signatures::not_yet::trait_object`: not available: it takes `&dyn ToString`
- function `signatures::not_yet::tuple`: not available: it takes `(u32, u32)`
- function `signatures::not_yet::wide`: not available: it takes `u128`
- module `signatures::offered`: a table
- enum `signatures::offered::EnumWithFunction`: a table
- associated function `signatures::offered::EnumWithFunction::count`: offered as `() -> u32`
- struct `signatures::offered::Fixed`: a table
- associated function `signatures::offered::Fixed::count`: offered as `() -> u32`
- type alias `signatures::offered::Lent`: not available: scripts only get functions
- union `signatures::offered::UnionWithFunction`: a table
- associated function `signatures::offered::UnionWithFunction::count`: offered as `() -> u32`
- field `signatures::offered::UnionWithFunction::whole`: not available: scripts only get functions
- struct `signatures::offered::WithField`: a table
- field `signatures::offered::WithField::count`: not available: scripts only get functions
- associated function `signatures::offered::WithField::count`: offered as `() -> u32`
- struct `signatures::offered::WithFunction`: a table
- associated function `signatures::offered::WithFunction::count`: offered as `() -> u32`
- method `signatures::offered::WithFunction::method`: not available: it takes `&WithFunction`
- function `signatures::offered::borrows`: offered as `(&str, &str) -> &str`
- function `signatures::offered::borrows_for_later`: offered as `(&str, &str) -> &str`
- function `signatures::offered::bytes`: offered as `(&[u8]) -> Vec<u8>`
- function `signatures::offered::ends`: offered as `() -> ()`
- function `signatures::offered::ends_of_comments`: offered as `() -> ()`
- function `signatures::offered::later`: offered as `() -> ()`
- function `signatures::offered::like_c`: offered as `(i32) -> i32`
- module `signatures::offered::names`: a table
- function `signatures::offered::names::end`: offered as `() -> ()`, which a script writes as `["end"]`
- function `signatures::offered::names::grüße`: offered as `() -> ()`, which a script writes as `["grüße"]`
- function `signatures::offered::names::loop`: offered as `() -> ()`
- module `signatures::offered::names::type`: a table
- function `signatures::offered::names::type::plain`: offered as `() -> ()`
- function `signatures::offered::never_later`: offered as `() -> ()`
- function `signatures::offered::nothing`: offered as `() -> ()`
- function `signatures::offered::numbers`: offered as `(u8, u64, usize, f64) -> i64`
- function `signatures::offered::optional`: offered as `(Option<u32>) -> Option<u32>`
- function `signatures::offered::parameters`: offered as `(f64, f64, f64, f64) -> f64`
- function `signatures::offered::several_results`: offered as `(&str) -> (&str, Option<u64>)`
- function `signatures::offered::several_texts`: offered as `() -> Vec<String>`
- function `signatures::offered::takes_several_texts`: offered as `(Vec<&str>, Vec<&[u8]>) -> ()`
- function `signatures::offered::text_for_ever`: offered as `() -> &str`
- function `signatures::offered::text_through_an_alias`: offered as `(&str) -> String`
- function `signatures::offered::yes_or_no`: offered as `(bool) -> bool`
