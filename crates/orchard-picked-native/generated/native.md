# What scripts get of `orchard`

| listed below | offered | not available |
|---|---|---|
| all | 156 | 19 |
| associated function | 9 | 1 |
| associated type | 0 | 1 |
| crate | 1 | 0 |
| enum | 1 | 0 |
| function | 97 | 7 |
| method | 31 | 3 |
| module | 5 | 1 |
| struct | 12 | 3 |
| trait | 0 | 1 |
| variant | 0 | 2 |

## Every public item

- crate `orchard`: a table
- struct `orchard::Basket`: a table, and a loop over a value gives `&str`
- method `orchard::Basket::add_all`: offered as `(&mut Basket, &Basket) -> ()`
- method `orchard::Basket::count`: offered as `(&Basket) -> usize`
- method `orchard::Basket::into_fruits`: not available: the package leaves it out: a script keeps its basket
- method `orchard::Basket::lid`: offered as `(&Basket) -> usize` (only on windows)
- associated function `orchard::Basket::new`: not available: the package leaves it out: scripts get their baskets with `packed`
- method `orchard::Basket::put`: offered as `(&mut Basket, &str) -> ()`
- method `orchard::Basket::shake`: offered as `(&mut Basket) -> usize` (only on linux and macos)
- method `orchard::Basket::top`: offered as `(&Basket) -> &str`
- struct `orchard::Bed`: a table, and a loop over a value gives `Sprout`
- associated function `orchard::Bed::new`: offered as `(u8) -> Bed`
- method `orchard::Bed::sow`: offered as `(&mut Bed) -> ()`
- struct `orchard::Claimed`: not available: a native module has no function in it
- struct `orchard::Harvest`: a table, without loops over a value: the package leaves it out: scripts only ask for the ripest
- method `orchard::Harvest::add`: offered as `(&mut Harvest, u32) -> ()`
- associated function `orchard::Harvest::new`: offered as `() -> Harvest`
- method `orchard::Harvest::ripest`: offered as `(&Harvest) -> Option<&Ripeness>`
- trait `orchard::Measure`: not available: scripts only get functions
- associated type `orchard::Measure::Size`: not available: scripts only get functions
- method `orchard::Measure::measure`: not available: it belongs to a trait
- struct `orchard::Pantry`: a table, and a loop over a value gives `(&K, &V)`
- method `orchard::Pantry::claim`: offered as `(&mut Pantry<K, V>, K, V) -> (), or the error 'claimed'`
- method `orchard::Pantry::counted`: offered as `(Pantry<K, V>) -> (Pantry<K, V>, usize)`
- method `orchard::Pantry::first`: offered as `(&Pantry<K, V>) -> Option<(&K, &V)>`
- method `orchard::Pantry::get`: offered as `(&Pantry<K, V>, &Q) -> Option<&V>`
- method `orchard::Pantry::has_value`: offered as `(&Pantry<K, V>, &V) -> bool`
- method `orchard::Pantry::insert`: offered as `(&mut Pantry<K, V>, K, V) -> Option<V>`
- method `orchard::Pantry::into_first`: offered as `(Pantry<K, V>) -> Option<(K, V)>`
- method `orchard::Pantry::is_empty`: offered as `(&Pantry<K, V>) -> bool`
- method `orchard::Pantry::len`: offered as `(&Pantry<K, V>) -> usize`
- associated function `orchard::Pantry::new`: offered as `() -> Pantry<K, V>`
- method `orchard::Pantry::pop_first`: offered as `(&mut Pantry<K, V>) -> Option<(K, V)>`
- method `orchard::Pantry::remove`: offered as `(&mut Pantry<K, V>, &Q) -> Option<V>`
- method `orchard::Pantry::set`: not available: a native module cannot take `Option<V>`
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
- struct `orchard::Sprout`: a table
- method `orchard::Sprout::number`: offered as `(&Sprout) -> u32`
- struct `orchard::Stamp`: not available: a native module has no function in it, but scripts can hold its values
- struct `orchard::Stock`: a table
- associated function `orchard::Stock::empty`: offered as `() -> Stock<T>`
- method `orchard::Stock::size`: offered as `(&Stock<T>) -> usize`
- struct `orchard::Stone`: a table
- associated function `orchard::Stone::dropped`: offered as `() -> u32`
- associated function `orchard::Stone::new`: offered as `() -> Stone`
- struct `orchard::Tags`: a table, and a loop over a value gives `(&str, usize)`
- method `orchard::Tags::add`: offered as `(&mut Tags, &str) -> ()`
- associated function `orchard::Tags::new`: offered as `() -> Tags`
- struct `orchard::Tree`: a table
- method `orchard::Tree::ripeness`: offered as `(&Tree) -> &Ripeness`
- method `orchard::Tree::seed`: offered as `(&Tree) -> Seed`
- struct `orchard::Windfall`: a table
- method `orchard::Windfall::days`: offered as `(&Windfall) -> u32`
- function `orchard::added`: offered as `(u32, u32) -> (u32, bool)`
- function `orchard::back`: offered as `(Option<isize>) -> Option<isize>`
- function `orchard::blossom`: offered as `(&str) -> Option<String>`
- function `orchard::bruise`: offered as `(&str) -> u32`
- function `orchard::bury`: offered as `(T, u32) -> u32`
- module `orchard::cellar`: a table
- function `orchard::cellar::jars`: offered as `() -> u32`
- module `orchard::cellar::shelf`: a table
- function `orchard::cellar::shelf::label`: offered as `(&str) -> String`
- function `orchard::compost`: offered as `(&str) -> ()`
- function `orchard::count_later`: offered as `(&str) -> u32, or an error by its kind, else 'parse_int_error'`
- function `orchard::count_trees`: offered as `(&str) -> u32, or an error by its kind, else 'parse_int_error'`
- function `orchard::crated`: offered as `(&str, u32) -> (Basket, Ripeness), or the error 'rotten'`
- function `orchard::days_left`: offered as `(u32) -> Option<u32>`
- function `orchard::deepest_root`: offered as `() -> i64`
- function `orchard::describe`: offered as `(f64) -> String` or `(&str) -> String`
- function `orchard::digits`: offered as `(&str, Option<u32>) -> Option<u32>, or an error by its kind, else 'parse_int_error'`
- function `orchard::double`: offered as `(f64) -> f64`
- function `orchard::doubled_i64`: offered as `(Option<i64>) -> Option<i64>`
- function `orchard::doubled_i64_later`: offered as `(Option<i64>) -> Option<i64>`
- function `orchard::doubled_u64`: offered as `(Option<u64>) -> Option<u64>`
- function `orchard::doubled_u64_later`: offered as `(Option<u64>) -> Option<u64>`
- function `orchard::drive_of`: offered as `(&str) -> Option<String>` (only on windows)
- function `orchard::end`: offered as `() -> &str`, which a script writes as `["end"]`
- function `orchard::first_word`: offered as `(&str) -> &str`
- function `orchard::further`: offered as `(Option<usize>) -> Option<usize>`
- function `orchard::gather`: not available: a native module cannot give an object from an `async` function: objects stay on the thread of the script, and the function runs on another
- function `orchard::glued`: offered as `(Vec<&[u8]>) -> Vec<u8>`
- function `orchard::graft`: offered as `(&str) -> String` (only on linux and macos)
- function `orchard::greeting`: not available: the package leaves it out: this package greets in its own words
- function `orchard::halves`: offered as `(&str) -> (&str, &str)`
- function `orchard::halves_later`: offered as `(&str) -> (&str, &str)`
- function `orchard::head`: offered as `(&[u8], usize) -> &[u8]`
- function `orchard::inked`: offered as `(&str) -> Option<Vec<u8>>`
- function `orchard::inventory`: offered as `(u32) -> (((u32, &str), (f64, bool)), ((Vec<u8>, Vec<String>), (Option<u64>, i64)))`
- function `orchard::is_ripe`: offered as `(u32) -> bool`
- function `orchard::joined`: offered as `(Vec<&str>) -> String`
- function `orchard::key_and_value`: offered as `(&str) -> Option<(&str, &str)>`
- function `orchard::key_and_value_later`: offered as `(&str) -> Option<(&str, &str)>`
- function `orchard::labels`: offered as `(Option<Vec<&str>>, Option<Vec<&[u8]>>) -> Option<Vec<String>>`
- function `orchard::larger`: offered as `(&str, &str) -> &str`
- function `orchard::lines`: offered as `(&[u8]) -> Option<Vec<Vec<u8>>>`
- function `orchard::lower`: offered as `(Option<i32>) -> Option<i32>`
- function `orchard::measure`: offered as `(f64) -> u32`
  - not `(&str) -> ((u32, u32), u32)`: a native module cannot have several results beside the other signatures of this function
- function `orchard::measured`: offered as `(&str, &str) -> ((u32, u32), (u32, u32)), or an error by its kind, else 'parse_int_error'`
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
- function `orchard::pick`: offered as `(&str) -> Option<Basket>`
- function `orchard::pitted`: offered as `(&str) -> &str`
- function `orchard::plant`: offered as `(f64) -> u32, or an error by its kind, else 'parse_int_error'` or `(&str) -> u32, or an error by its kind, else 'parse_int_error'`
- module `orchard::pond`: a table (only on linux)
- module `orchard::pond`: not available: a native module has no function in it (only on macos and windows)
- function `orchard::pond::frogs`: offered as `() -> u32` (only on linux)
- function `orchard::preserve`: offered as `(T) -> ()`
- function `orchard::priced`: offered as `(f64, Option<&str>) -> String` or `(&str, Option<&str>) -> String`
- function `orchard::prune`: offered as `(u32) -> ()`
- function `orchard::pruned`: not available: the future of an `async` function is not `Send`, so it stays on its thread, and a native module runs it on another
- function `orchard::rest`: offered as `() -> ()`
- function `orchard::reversed`: offered as `(&[u8]) -> Vec<u8>`
- function `orchard::ripen`: offered as `(u32) -> u32`
- module `orchard::ripening`: a table
- function `orchard::ripening::bells`: offered as `() -> u32`
- function `orchard::ripening::counted_until_bell`: offered as `(u32) -> ((String, u32), (bool, u32))`
- function `orchard::ripening::deaf_until_bell`: offered as `(u32) -> String`
- function `orchard::ripening::dropped`: offered as `() -> u32`
- function `orchard::ripening::finished`: offered as `() -> u32`
- function `orchard::ripening::ring`: offered as `() -> ()`
- function `orchard::ripening::runtime`: offered as `() -> String`
- function `orchard::ripening::started`: offered as `() -> u32`
- function `orchard::ripening::until_bell`: offered as `(u32) -> String`
- function `orchard::ripening::wait`: offered as `(u32) -> String`
- function `orchard::same`: offered as `(f64) -> f64` or `(&str) -> &str`
- function `orchard::season`: offered as `(u8) -> Season`
- function `orchard::season_limits`: offered as `() -> (&(u32, bool), &str)`
- function `orchard::seconds`: offered as `(u32) -> Option<u64>`
- function `orchard::shed`: not available: a module or a type has the same path
- module `orchard::shed`: a table
- function `orchard::shed::tools`: offered as `() -> u32`
- function `orchard::small`: offered as `(Option<u8>, Option<u16>, Option<i8>, Option<i16>) -> String`
- function `orchard::smaller`: offered as `(&str, &str) -> &str`
- function `orchard::sniff`: not available: it is async, and takes an object, which other tasks could use while it waits
- function `orchard::soaked`: offered as `(&str, &[u8]) -> Vec<u8>`
- function `orchard::sorted_by`: offered as `(Option<f64>, Option<bool>, Option<&str>, Option<&[u8]>) -> String`
- function `orchard::sorted_fruit`: offered as `(&str) -> ((&str, String), (bool, Vec<String>))`
- function `orchard::sorted_fruit_later`: offered as `(&str) -> ((&str, String), (bool, Vec<String>))`
- function `orchard::spoil`: offered as `(&str) -> u32`
- function `orchard::stamp`: offered as `() -> Stamp`
- function `orchard::stem`: offered as `(&str) -> Option<&str>`
- function `orchard::store`: offered as `(u32) -> u32` (only on linux and macos)
- function `orchard::store`: offered as `(&str) -> String` (only on windows)
- function `orchard::surveyed`: offered as `(&str) -> Option<((&str, u64), (Option<i64>, &[u8]))>`
- function `orchard::tail`: offered as `(&[u8]) -> Option<&[u8]>`
- function `orchard::trailing`: not available: a native module cannot return `(u32, Option<(u32, u32)>)`: an `Option` of a pair inside another pair gives one `nil` in place of two results, which a native module cannot say
- function `orchard::variety`: offered as `(&str) -> Option<String>`
- function `orchard::weed`: offered as `(T) -> ()`
- function `orchard::weigh`: offered as `(f64) -> f64, or the error 'rotten'`
- function `orchard::weigh_later`: offered as `(f64) -> f64, or the error 'rotten'`
- function `orchard::windfall`: offered as `(u32) -> Option<Windfall>`
- function `orchard::words`: offered as `(&str) -> Vec<String>`
- function `orchard::worm`: not available: a native module cannot return `orchard::soil::Worm`: the crate has no public name for the type

## Signatures that a native module of `orchard` does not have

| signatures | count |
|---|---|
| of the bindings | 150 |
| of the native module | 141 |
| not in it, for what it cannot do with objects | 1 |
| not in it, for several results | 2 |
| not in it, for `async` | 2 |
| not in it, for a value of any type | 1 |
| not in it, for something else | 0 |
| not in it, left out by the package | 3 |

- `orchard::Basket::into_fruits` `(Basket) -> Vec<String>`: the package leaves it out: a script keeps its basket
- `orchard::Basket::new` `() -> Basket`: the package leaves it out: scripts get their baskets with `packed`
- `orchard::Pantry::set` `(&mut Pantry<K, V>, K, Option<V>) -> Option<V>`: a native module cannot take `Option<V>`
- `orchard::gather` `(&str) -> Basket`: a native module cannot give an object from an `async` function: objects stay on the thread of the script, and the function runs on another
- `orchard::greeting` `(&str) -> String`: the package leaves it out: this package greets in its own words
- `orchard::measure` `(&str) -> ((u32, u32), u32)`: a native module cannot have several results beside the other signatures of this function
- `orchard::pruned` `() -> u32`: the future of an `async` function is not `Send`, so it stays on its thread, and a native module runs it on another
- `orchard::trailing` `(u32) -> (u32, Option<(u32, u32)>)`: a native module cannot return `(u32, Option<(u32, u32)>)`: an `Option` of a pair inside another pair gives one `nil` in place of two results, which a native module cannot say
- `orchard::worm` `() -> orchard::soil::Worm`: a native module cannot return `orchard::soil::Worm`: the crate has no public name for the type
