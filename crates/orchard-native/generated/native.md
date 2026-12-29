# What scripts get of `orchard`

| listed below | offered | not available |
|---|---|---|
| all | 58 | 15 |
| associated function | 3 | 1 |
| crate | 1 | 0 |
| enum | 1 | 0 |
| function | 34 | 8 |
| method | 12 | 1 |
| module | 3 | 0 |
| struct | 4 | 3 |
| variant | 0 | 2 |

## Every public item

- crate `orchard`: a table
- struct `orchard::Basket`: a table, without loops over a value: a native module cannot loop over values
- method `orchard::Basket::add_all`: offered as `(&mut Basket, &Basket) -> ()`
- method `orchard::Basket::count`: offered as `(&Basket) -> usize`
- method `orchard::Basket::into_fruits`: offered as `(Basket) -> Vec<String>`
- associated function `orchard::Basket::new`: offered as `() -> Basket`
- method `orchard::Basket::put`: offered as `(&mut Basket, &str) -> ()`
- method `orchard::Basket::top`: offered as `(&Basket) -> &str`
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
- function `orchard::bruise`: offered as `(&str) -> u32`
- module `orchard::cellar`: a table
- function `orchard::cellar::jars`: offered as `() -> u32`
- module `orchard::cellar::shelf`: a table
- function `orchard::cellar::shelf::label`: offered as `(&str) -> String`
- function `orchard::count_trees`: offered as `(&str) -> u32, or an error by its kind, else 'parse_int_error'`
- function `orchard::days_left`: not available: a native module cannot return `Option<u32>`
- function `orchard::deepest_root`: offered as `() -> i64`
- function `orchard::describe`: not available: a native module has one signature for each function
- function `orchard::double`: offered as `(f64) -> f64`
- function `orchard::end`: offered as `() -> &str`, which a script writes as `["end"]`
- function `orchard::first_word`: offered as `(&str) -> &str`
- function `orchard::greeting`: offered as `(&str) -> String`
- function `orchard::halves`: not available: a native module cannot return `(&str, &str)`
- function `orchard::head`: offered as `(&[u8], usize) -> &[u8]`
- function `orchard::is_ripe`: offered as `(u32) -> bool`
- function `orchard::joined`: not available: a native module cannot take `Vec<&str>`
- function `orchard::larger`: offered as `(&str, &str) -> &str`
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
- function `orchard::rest`: offered as `() -> ()`
- function `orchard::reversed`: offered as `(&[u8]) -> Vec<u8>`
- function `orchard::ripen`: not available: a native module cannot run an `async` function
- function `orchard::season`: offered as `(u8) -> Season`
- function `orchard::shed`: not available: a module or a type has the same path
- module `orchard::shed`: a table
- function `orchard::shed::tools`: offered as `() -> u32`
- function `orchard::smaller`: offered as `(&str, &str) -> &str`
- function `orchard::stamp`: offered as `() -> Stamp`
- function `orchard::stem`: offered as `(&str) -> Option<&str>`
- function `orchard::variety`: offered as `(&str) -> Option<String>`
- function `orchard::weigh`: offered as `(f64) -> f64, or the error 'rotten'`
- function `orchard::words`: offered as `(&str) -> Vec<String>`
- function `orchard::worm`: not available: a native module cannot return `orchard::soil::Worm`: the crate has no public name for the type
