# What scripts get of `orchard`

| listed below | offered | not available |
|---|---|---|
| all | 90 | 15 |
| associated function | 3 | 1 |
| associated type | 0 | 1 |
| crate | 1 | 0 |
| enum | 1 | 0 |
| function | 63 | 4 |
| method | 14 | 2 |
| module | 4 | 1 |
| struct | 4 | 3 |
| trait | 0 | 1 |
| variant | 0 | 2 |

## Every public item

- crate `orchard`: a table
- struct `orchard::Basket`: a table, without loops over a value: a native module cannot loop over values
- method `orchard::Basket::add_all`: offered as `(&mut Basket, &Basket) -> ()`
- method `orchard::Basket::count`: offered as `(&Basket) -> usize`
- method `orchard::Basket::into_fruits`: offered as `(Basket) -> Vec<String>`
- method `orchard::Basket::lid`: offered as `(&Basket) -> usize` (only on windows)
- associated function `orchard::Basket::new`: offered as `() -> Basket`
- method `orchard::Basket::put`: offered as `(&mut Basket, &str) -> ()`
- method `orchard::Basket::shake`: offered as `(&mut Basket) -> usize` (only on linux and macos)
- method `orchard::Basket::top`: offered as `(&Basket) -> &str`
- trait `orchard::Measure`: not available: scripts only get functions
- associated type `orchard::Measure::Size`: not available: scripts only get functions
- method `orchard::Measure::measure`: not available: it belongs to a trait
- struct `orchard::Ripeness`: a table
- method `orchard::Ripeness::days`: offered as `(Ripeness) -> u32`
- associated function `orchard::Ripeness::new`: offered as `(u32) -> Ripeness`
- method `orchard::Ripeness::ripen`: offered as `(&mut Ripeness) -> ()`
- struct `orchard::Rotten`: not available: a native module has no function in it
- enum `orchard::Season`: a table
- variant `orchard::Season::Autumn`: not available: scripts only get functions
- variant `orchard::Season::Spring`: not available: scripts only get functions
- method `orchard::Season::name`: offered as `(&Season) -> &str`
- struct `orchard::Seed`: a table
- method `orchard::Seed::generation`: offered as `(&Seed) -> u32`
- associated function `orchard::Seed::new`: offered as `() -> Seed`
- method `orchard::Seed::sprout`: offered as `(Seed) -> Tree`
- struct `orchard::Stamp`: not available: a native module has no function in it, but scripts can hold its values
- struct `orchard::Stock`: not available: a native module has no function in it
- associated function `orchard::Stock::empty`: not available: a native module cannot return `Stock<T>`: what is in it has a type of `luau-vm`, which no library has
- method `orchard::Stock::size`: not available: a native module cannot take `&Stock<T>`: what is in it has a type of `luau-vm`, which no library has
- struct `orchard::Tree`: a table
- method `orchard::Tree::ripeness`: offered as `(&Tree) -> &Ripeness`
- method `orchard::Tree::seed`: offered as `(&Tree) -> Seed`
- function `orchard::added`: offered as `(u32, u32) -> (u32, bool)`
- function `orchard::back`: offered as `(Option<isize>) -> Option<isize>`
- function `orchard::bruise`: offered as `(&str) -> u32`
- module `orchard::cellar`: a table
- function `orchard::cellar::jars`: offered as `() -> u32`
- module `orchard::cellar::shelf`: a table
- function `orchard::cellar::shelf::label`: offered as `(&str) -> String`
- function `orchard::count_trees`: offered as `(&str) -> u32, or an error by its kind, else 'parse_int_error'`
- function `orchard::days_left`: offered as `(u32) -> Option<u32>`
- function `orchard::deepest_root`: offered as `() -> i64`
- function `orchard::describe`: offered as `(f64) -> String` or `(&str) -> String`
- function `orchard::digits`: offered as `(&str, Option<u32>) -> Option<u32>, or an error by its kind, else 'parse_int_error'`
- function `orchard::double`: offered as `(f64) -> f64`
- function `orchard::doubled_i64`: offered as `(Option<i64>) -> Option<i64>`
- function `orchard::doubled_u64`: offered as `(Option<u64>) -> Option<u64>`
- function `orchard::drive_of`: offered as `(&str) -> Option<String>` (only on windows)
- function `orchard::end`: offered as `() -> &str`, which a script writes as `["end"]`
- function `orchard::first_word`: offered as `(&str) -> &str`
- function `orchard::further`: offered as `(Option<usize>) -> Option<usize>`
- function `orchard::glued`: offered as `(Vec<&[u8]>) -> Vec<u8>`
- function `orchard::graft`: offered as `(&str) -> String` (only on linux and macos)
- function `orchard::greeting`: offered as `(&str) -> String`
- function `orchard::halves`: offered as `(&str) -> (&str, &str)`
- function `orchard::head`: offered as `(&[u8], usize) -> &[u8]`
- function `orchard::inked`: offered as `(&str) -> Option<Vec<u8>>`
- function `orchard::is_ripe`: offered as `(u32) -> bool`
- function `orchard::joined`: offered as `(Vec<&str>) -> String`
- function `orchard::key_and_value`: offered as `(&str) -> Option<(&str, &str)>`
- function `orchard::labels`: offered as `(Option<Vec<&str>>, Option<Vec<&[u8]>>) -> Option<Vec<String>>`
- function `orchard::larger`: offered as `(&str, &str) -> &str`
- function `orchard::lines`: offered as `(&[u8]) -> Option<Vec<Vec<u8>>>`
- function `orchard::lower`: offered as `(Option<i32>) -> Option<i32>`
- function `orchard::measure`: offered as `(f64) -> u32`
  - not `(&str) -> ((u32, u32), u32)`: a native module cannot return `((u32, u32), u32)`: several results can only be single values, not a pair of them
- function `orchard::most_seeds`: offered as `() -> u64`
- function `orchard::next_i16`: offered as `(i16) -> i16`
- function `orchard::next_i32`: offered as `(i32) -> i32`
- function `orchard::next_i64`: offered as `(i64) -> i64`
- function `orchard::next_i8`: offered as `(i8) -> i8`
- function `orchard::next_isize`: offered as `(isize) -> isize`
- function `orchard::next_u16`: offered as `(u16) -> u16`
- function `orchard::next_u32`: offered as `(u32) -> u32`
- function `orchard::next_u64`: offered as `(u64) -> u64`
- function `orchard::next_u8`: offered as `(u8) -> u8`
- function `orchard::next_usize`: offered as `(usize) -> usize`
- function `orchard::packed`: offered as `(&str) -> Basket, or the error 'rotten'`
- function `orchard::pick`: not available: a native module cannot return `Option<Basket>`
- function `orchard::plant`: offered as `(f64) -> u32, or an error by its kind, else 'parse_int_error'` or `(&str) -> u32, or an error by its kind, else 'parse_int_error'`
- module `orchard::pond`: a table (only on linux)
- module `orchard::pond`: not available: a native module has no function in it (only on macos and windows)
- function `orchard::pond::frogs`: offered as `() -> u32` (only on linux)
- function `orchard::priced`: offered as `(f64, Option<&str>) -> String` or `(&str, Option<&str>) -> String`
- function `orchard::rest`: offered as `() -> ()`
- function `orchard::reversed`: offered as `(&[u8]) -> Vec<u8>`
- function `orchard::ripen`: not available: a native module cannot run an `async` function
- function `orchard::same`: offered as `(f64) -> f64` or `(&str) -> &str`
- function `orchard::season`: offered as `(u8) -> Season`
- function `orchard::seconds`: offered as `(u32) -> Option<u64>`
- function `orchard::shed`: not available: a module or a type has the same path
- module `orchard::shed`: a table
- function `orchard::shed::tools`: offered as `() -> u32`
- function `orchard::small`: offered as `(Option<u8>, Option<u16>, Option<i8>, Option<i16>) -> String`
- function `orchard::smaller`: offered as `(&str, &str) -> &str`
- function `orchard::sorted_by`: offered as `(Option<f64>, Option<bool>, Option<&str>, Option<&[u8]>) -> String`
- function `orchard::stamp`: offered as `() -> Stamp`
- function `orchard::stem`: offered as `(&str) -> Option<&str>`
- function `orchard::store`: offered as `(u32) -> u32` (only on linux and macos)
- function `orchard::store`: offered as `(&str) -> String` (only on windows)
- function `orchard::tail`: offered as `(&[u8]) -> Option<&[u8]>`
- function `orchard::variety`: offered as `(&str) -> Option<String>`
- function `orchard::weigh`: offered as `(f64) -> f64, or the error 'rotten'`
- function `orchard::words`: offered as `(&str) -> Vec<String>`
- function `orchard::worm`: not available: a native module cannot return `orchard::soil::Worm`: the crate has no public name for the type

## Signatures that a native module of `orchard` does not have

| signatures | count |
|---|---|
| of the bindings | 90 |
| of the native module | 84 |
| not in it, for what it cannot do with objects | 4 |
| not in it, for several results | 1 |
| not in it, for `async` | 1 |
| not in it, for a value of any type | 0 |
| not in it, for something else | 0 |

- `orchard::Stock::empty` `() -> Stock<T>`: a native module cannot return `Stock<T>`: what is in it has a type of `luau-vm`, which no library has
- `orchard::Stock::size` `(&Stock<T>) -> usize`: a native module cannot take `&Stock<T>`: what is in it has a type of `luau-vm`, which no library has
- `orchard::measure` `(&str) -> ((u32, u32), u32)`: a native module cannot return `((u32, u32), u32)`: several results can only be single values, not a pair of them
- `orchard::pick` `(&str) -> Option<Basket>`: a native module cannot return `Option<Basket>`
- `orchard::ripen` `(u32) -> u32`: a native module cannot run an `async` function
- `orchard::worm` `() -> orchard::soil::Worm`: a native module cannot return `orchard::soil::Worm`: the crate has no public name for the type
