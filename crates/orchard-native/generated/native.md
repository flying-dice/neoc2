# What scripts get of `orchard`

| listed below | offered | not available |
|---|---|---|
| all | 58 | 10 |
| associated function | 0 | 1 |
| crate | 1 | 0 |
| function | 53 | 4 |
| method | 0 | 2 |
| module | 4 | 1 |
| struct | 0 | 2 |

## Every public item

- crate `orchard`: a table
- struct `orchard::Basket`: not available: a native module has no function in it
- method `orchard::Basket::count`: not available: a native module cannot take `&Basket`
- associated function `orchard::Basket::new`: not available: a native module cannot return `Basket`
- method `orchard::Basket::put`: not available: a native module cannot take `&mut Basket`
- struct `orchard::Rotten`: not available: a native module has no function in it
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
- function `orchard::drive_of`: offered as `(&str) -> Option<String>` (only on windows)
- function `orchard::end`: offered as `() -> &str`, which a script writes as `["end"]`
- function `orchard::first_word`: offered as `(&str) -> &str`
- function `orchard::further`: offered as `(Option<usize>) -> Option<usize>`
- function `orchard::graft`: offered as `(&str) -> String` (only on linux and macos)
- function `orchard::greeting`: offered as `(&str) -> String`
- function `orchard::halves`: not available: a native module cannot return `(&str, &str)`
- function `orchard::head`: offered as `(&[u8], usize) -> &[u8]`
- function `orchard::is_ripe`: offered as `(u32) -> bool`
- function `orchard::joined`: offered as `(Vec<&str>) -> String`
- function `orchard::labels`: offered as `(Option<Vec<&str>>, Option<Vec<&[u8]>>) -> Option<Vec<String>>`
- function `orchard::larger`: offered as `(&str, &str) -> &str`
- function `orchard::lines`: offered as `(&[u8]) -> Option<Vec<Vec<u8>>>`
- function `orchard::lower`: offered as `(Option<i32>) -> Option<i32>`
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
- function `orchard::packed`: offered as `(Vec<&[u8]>) -> Vec<u8>`
- function `orchard::plant`: offered as `(f64) -> u32, or an error by its kind, else 'parse_int_error'` or `(&str) -> u32, or an error by its kind, else 'parse_int_error'`
- module `orchard::pond`: a table (only on linux)
- module `orchard::pond`: not available: a native module has no function in it (only on macos and windows)
- function `orchard::pond::frogs`: offered as `() -> u32` (only on linux)
- function `orchard::priced`: offered as `(f64, Option<&str>) -> String` or `(&str, Option<&str>) -> String`
- function `orchard::rest`: offered as `() -> ()`
- function `orchard::reversed`: offered as `(&[u8]) -> Vec<u8>`
- function `orchard::ripen`: not available: a native module cannot run an `async` function
- function `orchard::same`: offered as `(f64) -> f64` or `(&str) -> &str`
- function `orchard::seconds`: not available: a native module cannot return `Option<u64>`
- function `orchard::shed`: not available: a module or a type has the same path
- module `orchard::shed`: a table
- function `orchard::shed::tools`: offered as `() -> u32`
- function `orchard::small`: offered as `(Option<u8>, Option<u16>, Option<i8>, Option<i16>) -> String`
- function `orchard::smaller`: offered as `(&str, &str) -> &str`
- function `orchard::sorted_by`: offered as `(Option<f64>, Option<bool>, Option<&str>, Option<&[u8]>) -> String`
- function `orchard::stamp`: offered as `(&str) -> Option<Vec<u8>>`
- function `orchard::stem`: offered as `(&str) -> Option<&str>`
- function `orchard::store`: offered as `(u32) -> u32` (only on linux and macos)
- function `orchard::store`: offered as `(&str) -> String` (only on windows)
- function `orchard::tail`: offered as `(&[u8]) -> Option<&[u8]>`
- function `orchard::variety`: offered as `(&str) -> Option<String>`
- function `orchard::weigh`: offered as `(f64) -> f64, or the error 'rotten'`
- function `orchard::words`: offered as `(&str) -> Vec<String>`

## Signatures that a native module of `orchard` does not have

| signatures | count |
|---|---|
| of the bindings | 63 |
| of the native module | 57 |
| not in it, for objects | 3 |
| not in it, for several results | 1 |
| not in it, for a 64-bit integer in an `Option` | 1 |
| not in it, for `async` | 1 |
| not in it, for a value of any type | 0 |
| not in it, for something else | 0 |

- `orchard::Basket::count` `(&Basket) -> usize`: a native module cannot take `&Basket`
- `orchard::Basket::new` `() -> Basket`: a native module cannot return `Basket`
- `orchard::Basket::put` `(&mut Basket, &str) -> ()`: a native module cannot take `&mut Basket`
- `orchard::halves` `(&str) -> (&str, &str)`: a native module cannot return `(&str, &str)`
- `orchard::ripen` `(u32) -> u32`: a native module cannot run an `async` function
- `orchard::seconds` `(u32) -> Option<u64>`: a native module cannot return `Option<u64>`
