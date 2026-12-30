@module-bindgen
Feature: Make a native module from a crate
  As a Rust developer
  I want to offer a crate to users of `neoc` without writing the native module myself
  So that they can install it, and I see what it does not have

  `module-bindgen --native FOLDER CRATE` writes three files into the folder, from the plan that the bindings and the report
  come from: `native.rs`, the source of the library, which uses `neoc-module`, `native.luau`, the types of its functions,
  and `native.md`, the report, with a list of the signatures that the bindings have and the module has not. A native
  module carries less than bindings do, and the report says for each item why it is not there. Nothing gets the type
  `any` in its place.

  Several results are the values of a pair, and of pairs in it, up to 8, which can be missing together. A 64-bit integer can be
  missing as an argument, as a result, or in a pair. Objects, and an `Option` of one, can be among these results. A pair that ends
  with an `Option` of a pair is not in a native module, nor is a loop with an object among several values of each entry.

  A native module cannot combine every signature of a function with what a script chooses, an object of a type with a type
  parameter, several results, or a 64-bit integer that can be missing, with the others of that name. It then leaves out those with
  what a script chooses, if that is not enough those with a pair in a pair, and then all of these. The report names them. It cannot combine several
  signatures if one has an object. It then leaves out those with an object among several results, if that is not enough those with
  such results, and if that is not enough either, those that give an object that can be missing. It keeps what is left if that is one signature, or several without objects. Otherwise it has none.

  A native module converts no number to a text, and no text to a number, where Rust's caller could pass either. A function can
  demand only an order of a type, which texts and whole numbers have, and scripts only get the signature for texts. `max(10, 9)`
  is an error then, and not `"9"`. The type of an object is not open any more, so a number for its `u32` can still be a text. A function that takes only a text in Rust takes a number too, as Luau's own functions do.

  For an `async fn`, the library waits for the future on a thread of `neoc`, so the coroutine that calls it waits and the others go
  on. That needs the feature `async` of `neoc-module`. Objects stay on the thread of the script, so such a function cannot give one.

  Scripts hold values of the crate's types as objects, as with bindings, if the crate has a public name for the type. For each type
  parameter without a default, such a value has what the script chooses, as a map has: a boolean, a number, a text, a `u64` or an
  `i64`. A function cannot take an `Option` of one. A function that only takes a value, as Rust's `drop` does, takes any, as with bindings: an object is gone for the script then, and freed if the function drops it. It cannot also take a value that the library checks, such as an `Option<u32>`. The methods of an object are the functions in the table of its type that take such a value first. A function
  can return an `Option` of one, and a script gets `nil` for a `None`. Where scripts can loop over such a value with bindings,
  they can with the module too, if each entry is one value or a pair of single values that the library can give.

  Background:
    Given a Rust crate `shop` containing:
      """
      pub fn label(fruit: &str) -> &str { fruit }
      pub mod sales {
          pub fn count() -> u64 { u64::MAX }
      }
      pub struct Basket;
      impl Basket {
          pub fn new() -> Self { Basket }
          pub fn count(&self) -> usize { 0 }
      }
      pub fn describe(value: impl ToString) -> String { value.to_string() }
      pub fn halves(text: &str) -> (&str, &str) { text.split_at(text.len() / 2) }
      pub fn days_left(days: u32) -> Option<u32> { 100_u32.checked_sub(days) }
      pub fn cut(line: &str) -> Option<(&str, &str)> { line.split_once('=') }
      pub fn doubled(number: Option<u64>) -> Option<u64> { number.map(|number| number * 2) }
      pub fn corners() -> ((u32, u32), u32) { ((1, 2), 3) }
      pub fn edges() -> (u32, Option<(u32, u32)>) { (1, None) }
      pub fn filled() -> (Basket, u32) { (Basket, 1) }
      pub fn larger<T: Ord>(one: T, other: T) -> T { one.max(other) }
      pub fn greeting(name: &str) -> String { format!("Hello, {name}!") }
      pub fn joined(words: Vec<&str>) -> String { words.join(" ") }
      pub async fn ripen(days: u32) -> u32 { days + 1 }
      pub fn seconds(days: u32) -> Option<u64> { days.checked_add(1).map(u64::from) }
      pub trait Measure { type Size; fn measure(self) -> Self::Size; }
      impl Measure for f64 { type Size = u32; fn measure(self) -> u32 { 1 } }
      impl Measure for &str { type Size = ((u32, u32), u32); fn measure(self) -> ((u32, u32), u32) { ((1, 2), 3) } }
      pub fn measure<T: Measure>(value: T) -> T::Size { value.measure() }
      pub trait Weigh { type Weight; fn weigh(self) -> Self::Weight; }
      impl Weigh for f64 { type Weight = u32; fn weigh(self) -> u32 { 1 } }
      impl Weigh for &str { type Weight = u64; fn weigh(self) -> u64 { 2 } }
      pub fn weigh<T: Weigh>(value: T) -> T::Weight { value.weigh() }
      pub trait Split { type Parts; fn split(self) -> Self::Parts; }
      impl Split for f64 { type Parts = u32; fn split(self) -> u32 { 1 } }
      impl Split for &str { type Parts = (u32, u32); fn split(self) -> (u32, u32) { (2, 3) } }
      pub fn split<T: Split>(value: T) -> T::Parts { value.split() }
      pub trait Seek { type Found; fn seek(self) -> Self::Found; }
      impl Seek for f64 { type Found = u32; fn seek(self) -> u32 { 1 } }
      impl Seek for &str { type Found = Option<u64>; fn seek(self) -> Option<u64> { None } }
      pub fn seek<T: Seek>(value: T) -> T::Found { value.seek() }
      pub trait Pair { fn pair(self) -> (u32, u32); }
      impl Pair for f64 { fn pair(self) -> (u32, u32) { (4, 5) } }
      impl Pair for &str { fn pair(self) -> (u32, u32) { (6, 7) } }
      pub fn pair<T: Pair>(value: T) -> (u32, u32) { value.pair() }
      pub trait Tally { type Count; type Total: Default; }
      impl Tally for f64 { type Count = u64; type Total = u32; }
      impl Tally for &str { type Count = u64; type Total = ((u32, u32), u32); }
      pub fn tally<T: Tally>(of: T, count: T::Count) -> T::Total { Default::default() }
      impl Basket { pub fn split<T: Split>(&self, value: T) -> T::Parts { value.split() } }
      pub fn less<A: Ord + PartialOrd<B>, B: Ord>(one: A, other: B) -> bool { one < other }
      pub trait Checksum { fn checksum(self) -> u32; }
      impl Checksum for f64 { fn checksum(self) -> u32 { 1 } }
      impl Checksum for &[u8] { fn checksum(self) -> u32 { 2 } }
      pub fn checksum<T: Checksum>(value: T) -> u32 { value.checksum() }
      pub trait Digest { fn digest(self) -> u32; }
      impl Digest for f64 { fn digest(self) -> u32 { 1 } }
      impl Digest for Vec<u8> { fn digest(self) -> u32 { 2 } }
      pub fn digest<T: Digest>(value: T) -> u32 { value.digest() }
      pub trait Caption { fn caption(self) -> String; }
      impl Caption for &str { fn caption(self) -> String { self.to_owned() } }
      impl Caption for f32 { fn caption(self) -> String { "a number".to_owned() } }
      pub fn caption<T: Caption>(value: T) -> String { value.caption() }
      pub struct Span<T = u32>(T);
      impl<T> Span<T> {
          pub fn up_to(last: T) -> Self { Self(last) }
          pub fn with_last(self, last: T) -> Self { Self(last) }
      }
      impl Span<u32> { pub fn last(&self) -> u32 { self.0 } }
      pub struct Style;
      pub fn plain() -> Style { Style }
      pub trait Render { type Style; fn render(self, style: &Self::Style) -> String; }
      impl Render for f64 { type Style = Style; fn render(self, _: &Style) -> String { self.to_string() } }
      impl Render for String { type Style = Style; fn render(self, _: &Style) -> String { self } }
      pub fn render<T: Render>(value: T, style: &T::Style) -> String { value.render(style) }
      pub trait Pad { type Width; fn pad(self, width: Self::Width) -> String; }
      impl Pad for f64 { type Width = u32; fn pad(self, width: u32) -> String { width.to_string() } }
      impl Pad for i32 { type Width = String; fn pad(self, width: String) -> String { width } }
      pub fn padded<T: Pad>(value: T, width: T::Width) -> String { value.pad(width) }
      pub trait Encode { type Input: ?Sized; fn encode(self, input: &Self::Input) -> usize; }
      impl Encode for f64 { type Input = [u8]; fn encode(self, input: &[u8]) -> usize { input.len() } }
      impl Encode for i32 { type Input = u32; fn encode(self, input: &u32) -> usize { 4 } }
      pub fn encoded<T: Encode>(value: T, input: &T::Input) -> usize { value.encode(input) }
      pub trait Inspect { type Found; fn inspect(self) -> Self::Found; }
      impl Inspect for &str { type Found = bool; fn inspect(self) -> bool { true } }
      impl Inspect for f64 { type Found = (u32, bool); fn inspect(self) -> (u32, bool) { (1, true) } }
      pub fn inspect<T: Inspect<Found = R>, R>(value: T) -> R { value.inspect() }
      pub fn parsed<T: std::str::FromStr + std::fmt::Display>(value: T) -> String { value.to_string() }
      """

  Scenario: The command writes the source, the types and the report of a native module
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then it writes `native.luau`, `native.md` and `native.rs` into `out`
    And it says on stderr "functions of `shop` in the native module: 34, not in it: 15."
    And `out/native.rs` has the line "::neoc_module::export!(|| ::neoc_module::Module::new()"

  Scenario: The report says why a native module does not have an item
    Given a package that uses `shop`, `luau-vm` and `neoc-module` with its feature `async`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "- function `shop::label`: offered as `(&str) -> &str`"
    And `out/native.md` has the line "- struct `shop::Basket`: a table"
    And `out/native.md` has the line "- associated function `shop::Basket::new`: offered as `() -> Basket`"
    And `out/native.md` has the line "- method `shop::Basket::count`: offered as `(&Basket) -> usize`"
    And `out/native.md` has the line "- function `shop::corners`: offered as `() -> ((u32, u32), u32)`"
    And `out/native.md` has the line "- function `shop::edges`: not available: a native module cannot return `(u32, Option<(u32, u32)>)`: an `Option` of a pair inside another pair gives one `nil` in place of two results, which a native module cannot say"
    And `out/native.md` has the line "- function `shop::filled`: offered as `() -> (Basket, u32)`"
    And `out/native.md` has the line "- function `shop::ripen`: offered as `(u32) -> u32`"

  Scenario: A native module waits for an `async` function
    Given a package that uses `shop`, `luau-vm` and `neoc-module` with its feature `async`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.rs` has the line "    .function_that_can_ask("ripen", |waiting: &::neoc_module::Waiting, a0: u32| -> u32 { ::neoc_module::block_on(waiting, ::shop::ripen(a0)) })"
    And the package builds with `out/native.rs` as its library

  Scenario: An `async` function needs the feature `async` of `neoc-module`
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "- function `shop::ripen`: not available: a native module only runs an `async` function with the feature `async` of `neoc-module`"
    And `out/native.md` has the line "| not in it, for `async` | 1 |"

  Scenario: An `async` function cannot give or take an object
    Given a Rust crate `shop` containing:
      """
      pub struct Basket;
      impl Basket { pub fn count(&self) -> usize { 0 } }
      pub async fn restock() -> Basket { Basket }
      pub async fn sorted() -> (Basket, u32) { (Basket, 0) }
      pub async fn inspect(basket: &Basket) -> usize { basket.count() }
      """
    And a package that uses `shop`, `luau-vm` and `neoc-module` with its feature `async`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has a line that begins with "- function `shop::restock`: not available: a native module cannot give an object from an `async` function: "
    And `out/native.md` has a line that begins with "- function `shop::sorted`: not available: a native module cannot give an object from an `async` function: "
    And `out/native.md` has the line "- function `shop::inspect`: not available: it is async, and takes an object, which other tasks could use while it waits"
    And `out/native.md` has the line "| not in it, for `async` | 2 |"

  Scenario: An `async` function whose future stays on its thread is left out
    A native module runs a future on another thread than the script's. A function that uses state of its thread says so with a value
    that is not `Send`, which it holds across an `await`. The bindgen reads this from the compiled crate.

    Given a Rust crate `shop` containing:
      """
      use std::{cell::Cell, marker::PhantomData};
      thread_local! { static SOLD: Cell<u32> = const { Cell::new(0) }; }
      pub fn sell() { SOLD.set(SOLD.get() + 1); }
      struct OnItsThread(PhantomData<*const ()>);
      impl Drop for OnItsThread { fn drop(&mut self) {} }
      pub async fn sold() -> u32 {
          let _on_its_thread = OnItsThread(PhantomData);
          std::future::ready(()).await;
          SOLD.get()
      }
      pub async fn price() -> u32 { std::future::ready(2).await }
      """
    And a package that uses `shop`, `luau-vm` and `neoc-module` with its feature `async`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has a line that begins with "- function `shop::sold`: not available: the future of an `async` function is not `Send`, "
    And `out/native.md` has the line "- function `shop::price`: offered as `() -> u32`"
    And `out/native.md` has the line "| not in it, for `async` | 1 |"

  Scenario: Several results and 64-bit integers that can be missing are in a native module
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "- function `shop::halves`: offered as `(&str) -> (&str, &str)`"
    And `out/native.md` has the line "- function `shop::cut`: offered as `(&str) -> Option<(&str, &str)>`"
    And `out/native.md` has the line "- function `shop::seconds`: offered as `(u32) -> Option<u64>`"
    And `out/native.md` has the line "- function `shop::doubled`: offered as `(Option<u64>) -> Option<u64>`"
    And the package builds with `out/native.rs` as its library

  # Alone, as all packages are built in one folder, and this one runs what is built there.
  @serial
  Scenario: A number is no text where Rust's caller could pass either
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    And the package runs `main.luau` with `out/native.rs` as its native module:
      """
      local shop = require("./module/native")
      local function try(call, ...)
          local ok, result = pcall(call, ...)
          print(typeof(result), result)
      end
      try(shop.larger, 10, 9)
      try(shop.larger, "10", 9)
      try(shop.larger, "b", "a")
      try(shop.measure, "12")
      try(shop.measure, 12)
      try(shop.greeting, 12)
      try(shop.split, "12")
      try(shop.split, 12)
      try(shop.seek, "12")
      try(shop.seek, 12)
      print(shop.pair(12))
      print(shop.pair("12"))
      try(shop.tally, 12, "3")
      try(shop.tally, 12, 3)
      try(shop.less, 10, 9)
      try(shop.less, "a", "b")
      try(shop.checksum, "12")
      try(shop.checksum, 12)
      try(shop.digest, "12")
      try(shop.digest, 12)
      try(shop.caption, 12)
      try(shop.caption, "12")
      try(shop.Span.up_to, "12")
      print(shop.Span.up_to(1):with_last("12"):last())
      try(shop.render, "0012", shop.plain())
      try(shop.render, 12, shop.plain())
      try(shop.padded, 12, "0012")
      try(shop.padded, 12, 3)
      try(shop.encoded, 12, 34)
      try(shop.encoded, 12, "34")
      try(shop.inspect, 12)
      try(shop.inspect, "12")
      try(shop.parsed, "0012")
      try(shop.parsed, 12)
      """
    Then it prints:
      """
      string	larger: invalid argument #1 (string expected, got number)
      string	larger: invalid argument #2 (string expected, got number)
      string	b
      string	measure: invalid argument #1 (number expected, got string)
      number	1
      string	Hello, 12!
      string	split: invalid argument #1 (number expected, got string)
      number	1
      string	seek: invalid argument #1 (number expected, got string)
      number	1
      4	5
      6	7
      string	invalid argument #2 to 'tally' (u64 expected, got string)
      number	0
      string	less: invalid argument #1 (string expected, got number)
      boolean	true
      string	checksum: invalid argument #1 (number expected, got string)
      number	1
      string	digest: invalid argument #1 (number expected, got string)
      number	1
      string	caption: invalid argument #1 (string expected, got number)
      string	12
      string	up_to: invalid argument #1 (number expected, got string)
      12
      string	render: invalid argument #1 (number expected, got string)
      string	12
      string	padded: invalid argument #2 (number expected, got string)
      string	3
      string	encoded: invalid argument #2 (string expected, got number)
      number	2
      string	inspect: invalid argument #1 (string expected, got number)
      boolean	true
      string	parsed: invalid argument #1 (number expected, got string)
      string	12
      """

  @serial
  Scenario: `max` and `min` of the standard library take no numbers
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out std` in this folder
    And the package runs `main.luau` with `out/native.rs` as its native module:
      """
      local std = require("./module/native")
      print(select(2, pcall(std.cmp.max, 10, 9)))
      print(select(2, pcall(std.cmp.min, 10, 9)))
      """
    Then it prints:
      """
      max: invalid argument #1 (string expected, got number)
      min: invalid argument #1 (string expected, got number)
      """

  Scenario: What a script chooses, can leave out or passes as a list is in a native module
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "- function `shop::describe`: offered as `(f64) -> String` or `(&str) -> String`"
    And `out/native.md` has the line "- function `shop::days_left`: offered as `(u32) -> Option<u32>`"
    And `out/native.md` has the line "- function `shop::joined`: offered as `(Vec<&str>) -> String`"
    And the package builds with `out/native.rs` as its library

  Scenario: A function keeps the signatures that a native module can have, and the report names the others
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "- function `shop::measure`: offered as `(f64) -> u32`"
    And `out/native.md` has the line "  - not `(&str) -> ((u32, u32), u32)`: a native module cannot have several results beside the other signatures of this function"

  # Alone, as the one below.
  @serial
  Scenario: The values of pairs in each other are each a result, as with bindings
    Given a Rust crate `shop` containing:
      """
      pub fn corners(name: &str) -> ((&str, u64), (bool, Vec<String>)) { ((name, u64::MAX), (true, Vec::new())) }
      pub fn found(name: &str) -> Option<((u32, &str), (Option<u32>, f64))> {
          (!name.is_empty()).then(|| ((1, name), (None, 2.5)))
      }
      pub fn counted(text: &str) -> Result<((u32, u32), u32), std::num::ParseIntError> { text.parse().map(|one| ((one, 2), 3)) }
      """
    And a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    And the package runs `main.luau` with `out/native.rs` as its native module:
      """
      local shop = require("./module/native")
      local name, most, is_there, rest = shop.corners("plum")
      print(name, most, is_there, #rest, select("#", shop.corners("plum")))
      print(shop.found("pear"))
      print(select("#", shop.found("")), shop.found(""))
      print(shop.counted("1"))
      """
    Then it prints:
      """
      plum	18446744073709551615	true	0	4
      1	pear	nil	2.5
      1	nil
      1	2	3
      """

  # Their kind only says how many values there are.
  Scenario: Signatures with as many results of other kinds cannot both be in a native module
    Given a Rust crate `shop` containing:
      """
      pub trait Count { type Values; fn count(self) -> Self::Values; }
      impl Count for f64 { type Values = ((u32, u32), (u32, u32)); fn count(self) -> Self::Values { ((1, 2), (3, 4)) } }
      impl Count for &str { type Values = ((u32, u32), (u32, bool)); fn count(self) -> Self::Values { ((1, 2), (3, true)) } }
      pub fn count<T: Count>(value: T) -> T::Values { value.count() }
      """
    And a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has a line that begins with "- function `shop::count`: not available: rustc refuses it: "
    And the package builds with `out/native.rs` as its library

  Scenario: The values of pairs in each other take no signature from a function
    Given a Rust crate `shop` containing:
      """
      pub trait Split { type Parts; fn split(self) -> Self::Parts; }
      impl Split for f64 { type Parts = (u32, u32); fn split(self) -> (u32, u32) { (1, 2) } }
      impl Split for &str { type Parts = ((u32, u32), u32); fn split(self) -> Self::Parts { ((1, 2), 3) } }
      pub fn split<T: Split>(value: T) -> T::Parts { value.split() }
      pub trait Seek { type Found; fn seek(self) -> Self::Found; }
      impl Seek for f64 { type Found = Option<u64>; fn seek(self) -> Option<u64> { Some(1) } }
      impl Seek for &str { type Found = ((u32, u32), bool); fn seek(self) -> Self::Found { ((1, 2), true) } }
      pub fn seek<T: Seek>(value: T) -> T::Found { value.seek() }
      pub trait Weigh<U> { type Weight; fn weigh(self, other: U) -> Self::Weight; }
      impl Weigh<f64> for f64 { type Weight = (u32, u32); fn weigh(self, _: f64) -> (u32, u32) { (1, 2) } }
      impl Weigh<&str> for f64 { type Weight = ((u32, u32), (u32, u32)); fn weigh(self, _: &str) -> Self::Weight { ((1, 2), (3, 4)) } }
      impl Weigh<&str> for &str { type Weight = u32; fn weigh(self, _: &str) -> u32 { 1 } }
      pub fn weigh<T: Weigh<U>, U>(value: T, other: U) -> T::Weight { value.weigh(other) }
      """
    And a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "- function `shop::split`: offered as `(f64) -> (u32, u32)`"
    And `out/native.md` has the line "  - not `(&str) -> ((u32, u32), u32)`: a native module cannot have several results beside the other signatures of this function"
    And `out/native.md` has the line "- function `shop::seek`: offered as `(f64) -> Option<u64>`"
    And `out/native.md` has the line "  - not `(&str) -> ((u32, u32), bool)`: a native module cannot have several results beside the other signatures of this function"
    And `out/native.md` has the line "- function `shop::weigh`: offered as `(&str, &str) -> u32`"
    And `out/native.md` has the line "  - not `(f64, f64) -> (u32, u32)`: a native module cannot have several results beside the other signatures of this function"
    And `out/native.md` has the line "  - not `(f64, &str) -> ((u32, u32), (u32, u32))`: a native module cannot have several results beside the other signatures of this function"
    And the package builds with `out/native.rs` as its library

  Scenario: A new kind of result does not take a signature from a function
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "- function `shop::split`: offered as `(f64) -> u32`"
    And `out/native.md` has the line "  - not `(&str) -> (u32, u32)`: a native module cannot have several results beside the other signatures of this function"
    And `out/native.md` has the line "- function `shop::seek`: offered as `(f64) -> u32`"
    And `out/native.md` has the line "  - not `(&str) -> Option<u64>`: a native module cannot have a 64-bit integer in an `Option` beside the other signatures of this function"
    And `out/native.md` has the line "- function `shop::pair`: offered as `(f64) -> (u32, u32)` or `(&str) -> (u32, u32)`"

  Scenario: A new kind of result does not take a signature from a method
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "- method `shop::Basket::split`: offered as `(&Basket, f64) -> u32`"
    And `out/native.md` has the line "  - not `(&Basket, &str) -> (u32, u32)`: a native module cannot have several results beside the other signatures of this function"
    And the package builds with `out/native.rs` as its library

  Scenario: A new kind of result does not take a signature beside one with an object
    Given a Rust crate `shop` containing:
      """
      pub struct Stamp;
      pub trait Find { type Found; fn find(self) -> Self::Found; }
      impl Find for f64 { type Found = Option<Stamp>; fn find(self) -> Option<Stamp> { Some(Stamp) } }
      impl Find for &str { type Found = (u32, u32); fn find(self) -> (u32, u32) { (1, 2) } }
      pub fn find<T: Find>(value: T) -> T::Found { value.find() }
      pub trait Seek { type Found; fn seek(self) -> Self::Found; }
      impl Seek for f64 { type Found = Option<u64>; fn seek(self) -> Option<u64> { Some(1) } }
      impl Seek for &str { type Found = Option<Stamp>; fn seek(self) -> Option<Stamp> { Some(Stamp) } }
      pub fn seek<T: Seek>(value: T) -> T::Found { value.seek() }
      pub trait Render { type Style: ?Sized; type Output; fn render(self, style: &Self::Style) -> Self::Output; }
      impl Render for f64 { type Style = str; type Output = u32; fn render(self, _: &str) -> u32 { 1 } }
      impl Render for &str { type Style = Stamp; type Output = (u32, u32); fn render(self, _: &Stamp) -> (u32, u32) { (1, 2) } }
      pub fn render<T: Render, U: ToString>(value: T, style: &T::Style, label: U) -> T::Output { value.render(style) }
      """
    And a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "- function `shop::find`: offered as `(f64) -> Option<Stamp>`"
    And `out/native.md` has the line "  - not `(&str) -> (u32, u32)`: a native module cannot have several results beside the other signatures of this function"
    And `out/native.md` has the line "- function `shop::seek`: offered as `(&str) -> Option<Stamp>`"
    And `out/native.md` has the line "- function `shop::render`: offered as `(f64, &str, f64) -> u32` or `(f64, &str, &str) -> u32`"
    And `out/native.md` has the line "  - not `(f64) -> Option<u64>`: a native module cannot have a 64-bit integer in an `Option` beside the other signatures of this function"
    And the package builds with `out/native.rs` as its library

  Scenario: A native module gives objects among several results
    Given a Rust crate `shop` containing:
      """
      mod back {
          pub struct Crate;
      }
      pub struct Reader;
      pub struct Writer;
      impl Writer {
          pub fn split(self) -> (Reader, Writer) { (Reader, self) }
      }
      pub fn pipe() -> (Reader, Writer) { (Reader, Writer) }
      pub fn nested(there: bool) -> Option<((Reader, u32), (Option<Writer>, &'static str))> { None }
      pub fn lent(both: &(u32, u32)) -> Result<(Reader, usize), std::fmt::Error> { Ok((Reader, 1)) }
      pub fn packed() -> (back::Crate, u32) { (back::Crate, 1) }
      pub fn trailing() -> (Reader, Option<(u32, u32)>) { (Reader, None) }
      """
    And a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    And a file `right.luau` containing:
      """
      --!strict
      local shop = require("./package/out/native")
      local reader: shop.Reader, writer: shop.Writer = shop.pipe()
      local again: shop.Reader = writer:split()
      local first: shop.Reader?, number: number?, second: shop.Writer?, name: string? = shop.nested(true)
      print(reader, again, first, number, second, name)
      """
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "- function `shop::pipe`: offered as `() -> (Reader, Writer)`"
    And `out/native.md` has the line "- method `shop::Writer::split`: offered as `(Writer) -> (Reader, Writer)`"
    And `out/native.md` has the line "- function `shop::nested`: offered as `(bool) -> Option<((Reader, u32), (Option<Writer>, &str))>`"
    And `out/native.md` has the line "- function `shop::packed`: not available: a native module cannot return `(shop::back::Crate, u32)`: the crate has no public name for the type"
    And `out/native.md` has the line "- function `shop::trailing`: not available: a native module cannot return `(Reader, Option<(u32, u32)>)`: an `Option` of a pair inside another pair gives one `nil` in place of two results, which a native module cannot say"
    When I check `right.luau` with Luau's type checker
    Then it finds nothing
    And the package builds with `out/native.rs` as its library

  Scenario: An object among several results does not take a signature from a function
    A module that had a signature before such results keeps it.

    Given a Rust crate `shop` containing:
      """
      pub struct Stamp;
      pub trait Find { type Found; fn find(self) -> Self::Found; }
      impl Find for f64 { type Found = u32; fn find(self) -> u32 { 1 } }
      impl Find for &str { type Found = (Stamp, u32); fn find(self) -> (Stamp, u32) { (Stamp, 2) } }
      pub fn find<T: Find>(value: T) -> T::Found { value.find() }
      pub trait Seek { type Found; fn seek(self) -> Self::Found; }
      impl Seek for f64 { type Found = (Stamp, u32); fn seek(self) -> (Stamp, u32) { (Stamp, 1) } }
      impl Seek for &str { type Found = Option<Stamp>; fn seek(self) -> Option<Stamp> { Some(Stamp) } }
      pub fn seek<T: Seek>(value: T) -> T::Found { value.seek() }
      pub trait Render { type Output; fn render(self) -> Self::Output; }
      impl Render for f64 { type Output = u32; fn render(self) -> u32 { 1 } }
      impl Render for &str { type Output = (Option<Stamp>, u32); fn render(self) -> (Option<Stamp>, u32) { (None, 2) } }
      pub fn render<T: Render, U: ToString>(value: T, label: U) -> T::Output { value.render() }
      pub trait Both { fn both(self) -> (Stamp, u32); }
      impl Both for f64 { fn both(self) -> (Stamp, u32) { (Stamp, 1) } }
      impl Both for &str { fn both(self) -> (Stamp, u32) { (Stamp, 2) } }
      pub fn both<T: Both>(value: T) -> (Stamp, u32) { value.both() }
      """
    And a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "- function `shop::find`: offered as `(f64) -> u32`"
    And `out/native.md` has the line "  - not `(&str) -> (Stamp, u32)`: a native module cannot have an object among several results beside the other signatures of this function"
    And `out/native.md` has the line "- function `shop::seek`: offered as `(&str) -> Option<Stamp>`"
    And `out/native.md` has the line "  - not `(f64) -> (Stamp, u32)`: a native module cannot have an object among several results beside the other signatures of this function"
    And `out/native.md` has the line "- function `shop::render`: offered as `(f64, f64) -> u32` or `(f64, &str) -> u32`"
    And `out/native.md` has the line "- function `shop::both`: not available: a native module cannot have several signatures with objects"
    And the package builds with `out/native.rs` as its library

  Scenario: An argument that is a 64-bit integer needs no check against texts
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "- function `shop::tally`: offered as `(f64, u64) -> u32`"

  Scenario: A function whose signatures rustc refuses together is not in a native module
    If two signatures differ in an argument, a native module takes all of them as plain data, and gives results that differ as
    plain data too. That has no 64-bit integers.

    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has a line that begins with "- function `shop::weigh`: not available: rustc refuses it: "

  Scenario: Luau's checker finds a mistake before a script runs
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    And a file `right.luau` containing:
      """
      --!strict
      local shop = require("./package/out/native")
      local label: string = shop.label("pears")
      local count: shop.u64 = shop.sales.count()
      local described: string = shop.describe(1) .. shop.describe("pears")
      local left: number? = shop.days_left(1)
      print(label, count, described, left, shop.joined({ "pears" }))
      """
    And a file `main.luau` containing:
      """
      --!strict
      local shop = require("./package/out/native")
      shop.label(1)
      """
    When I run `module-bindgen --native out shop` in this folder
    And I check `right.luau` with Luau's type checker
    Then it finds nothing
    When I check `main.luau` with Luau's type checker
    Then it reports line 3, and no other

  Scenario: Scripts hold an object of a crate
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    And the Luau types of `shop` are in my project
    And a file `right.luau` containing:
      """
      --!strict
      local shop = require("./package/out/native")
      local basket: shop.Basket = shop.Basket.new()
      local count: number = basket:count() + shop.Basket.count(basket)
      print(count)
      """
    And a file `main.luau` containing:
      """
      --!strict
      local shop = require("./package/out/native")
      local bound = require("@rust/shop")
      local basket = shop.Basket.new()
      basket.new()
      shop.Basket.count(bound.Basket.new())
      bound.Basket.count(basket)
      """
    When I run `module-bindgen --native out shop` in this folder
    And I check `right.luau` with Luau's type checker
    Then it finds nothing
    When I check `main.luau` with Luau's type checker
    Then it reports the lines 5, 6 and 7, and no other
    And the package builds with `out/native.rs` as its library

  Scenario: Scripts loop over an object of a crate, and can get one that is missing
    Given a Rust crate `stall` containing:
      """
      pub struct Fruit;
      impl Fruit {
          pub fn weight(&self) -> u32 { 100 }
      }
      pub struct Basket(Vec<String>);
      impl Basket {
          pub fn new() -> Self { Basket(Vec::new()) }
          pub fn put(&mut self, fruit: &str) { self.0.push(fruit.to_owned()) }
          pub fn pick(&self) -> Option<Fruit> { Some(Fruit) }
      }
      impl<'a> IntoIterator for &'a Basket {
          type Item = &'a String;
          type IntoIter = std::slice::Iter<'a, String>;
          fn into_iter(self) -> Self::IntoIter { self.0.iter() }
      }
      pub struct Tree(u32);
      pub fn plant() -> Tree { Tree(3) }
      impl<'a> IntoIterator for &'a Tree {
          type Item = Fruit;
          type IntoIter = std::iter::Map<std::ops::Range<u32>, fn(u32) -> Fruit>;
          fn into_iter(self) -> Self::IntoIter { (0..self.0).map(|_| Fruit) }
      }
      """
    And a package that uses `stall`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    And a file `right.luau` containing:
      """
      --!strict
      local stall = require("./package/out/native")
      local basket = stall.Basket.new()
      for fruit in basket do
          local name: string = fruit
          print(name)
      end
      for fruit in stall.plant() do
          local weight: number = fruit:weight()
          print(weight)
      end
      local picked: stall.Fruit? = basket:pick()
      print(picked)
      """
    And a file `main.luau` containing:
      """
      --!strict
      local stall = require("./package/out/native")
      for fruit in stall.Basket.new() do
          fruit:weight()
      end
      local weight = stall.Basket.new():pick():weight()
      print(weight)
      """
    When I run `module-bindgen --native out stall` in this folder
    Then `out/native.md` has the line "- struct `stall::Basket`: a table, and a loop over a value gives `&String`"
    And `out/native.md` has the line "- struct `stall::Tree`: a table, and a loop over a value gives `Fruit`"
    And `out/native.md` has the line "- method `stall::Basket::pick`: offered as `(&Basket) -> Option<Fruit>`"
    And `out/native.rs` has the line "            .iterable(::neoc_module::copied)"
    When I check `right.luau` with Luau's type checker
    Then it finds nothing
    When I check `main.luau` with Luau's type checker
    Then it reports the lines 4 and 6, and no other
    And the package builds with `out/native.rs` as its library

  Scenario: The report says why a native module has no loop over a value
    Given a Rust crate `stall` containing:
      """
      mod back {
          pub struct Crate;
      }
      pub struct Tags(Vec<String>);
      impl Tags {
          pub fn new() -> Self { Tags(Vec::new()) }
      }
      impl<'a> IntoIterator for &'a Tags {
          type Item = ((&'a str, usize), usize);
          type IntoIter = std::iter::Map<std::slice::Iter<'a, String>, fn(&String) -> ((&str, usize), usize)>;
          fn into_iter(self) -> Self::IntoIter { self.0.iter().map(|tag| ((tag, tag.len()), 1)) }
      }
      pub struct Sold;
      pub struct Sales;
      impl Sales {
          pub fn new() -> Self { Sales }
      }
      impl<'a> IntoIterator for &'a Sales {
          type Item = (u32, Sold);
          type IntoIter = std::option::IntoIter<(u32, Sold)>;
          fn into_iter(self) -> Self::IntoIter { Some((1, Sold)).into_iter() }
      }
      pub struct Store;
      impl Store {
          pub fn new() -> Self { Store }
          pub fn row(&self) -> Row { Row(Tags::new()) }
      }
      impl<'a> IntoIterator for &'a Store {
          type Item = back::Crate;
          type IntoIter = std::option::IntoIter<back::Crate>;
          fn into_iter(self) -> Self::IntoIter { Some(back::Crate).into_iter() }
      }
      pub struct Row(Tags);
      impl<'a> IntoIterator for &'a Row {
          type Item = ((&'a str, usize), usize);
          type IntoIter = <&'a Tags as IntoIterator>::IntoIter;
          fn into_iter(self) -> Self::IntoIter { (&self.0).into_iter() }
      }
      """
    And a package that uses `stall`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out stall` in this folder
    Then `out/native.md` has the line "- struct `stall::Tags`: a table, without loops over a value: a native module can only give single values for each entry, not a pair of them"
    And `out/native.md` has the line "- struct `stall::Sales`: a table, without loops over a value: a native module cannot give an object as one of several results"
    And `out/native.md` has the line "- struct `stall::Store`: a table, without loops over a value: a native module cannot give `stall::back::Crate`: the crate has no public name for the type"
    And `out/native.md` has the line "- struct `stall::Row`: not available: a native module has no function in it, but scripts can hold its values. Without loops over a value: a native module can only give single values for each entry, not a pair of them"
    And the package builds with `out/native.rs` as its library

  Scenario: The report says which values a native module cannot hold
    Given a Rust crate `stall` containing:
      """
      mod back {
          pub struct Crate;
      }
      pub fn unpacked() -> back::Crate { back::Crate }
      pub struct Basket;
      pub fn pick() -> Option<Basket> { None }
      pub struct Stamp;
      pub fn stamp() -> Stamp { Stamp }
      pub struct Bag<S = u8>(S);
      impl Bag { pub fn new() -> Self { Bag(0) } }
      pub fn large_bag() -> Bag<u16> { Bag(0) }
      pub struct Stock<T>(Vec<T>);
      impl<T> Stock<T> {
          pub fn size(&self) -> usize { self.0.len() }
      }
      pub fn empty(basket: Basket, limit: Option<u32>) {}
      pub fn mark(stamp: &Stamp, with: impl ToString) -> String { with.to_string() }
      pub fn keep<T: Ord>(basket: Basket, by: T) {}
      """
    And a package that uses `stall`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out stall` in this folder
    Then `out/native.md` has the line "- struct `stall::Basket`: not available: a native module has no function in it, but scripts can hold its values"
    And `out/native.md` has the line "- struct `stall::Stamp`: not available: a native module has no function in it, but scripts can hold its values"
    And `out/native.md` has the line "- function `stall::pick`: offered as `() -> Option<Basket>`"
    And `out/native.md` has the line "- associated function `stall::Bag::new`: offered as `() -> Bag`"
    And `out/native.md` has the line "- function `stall::large_bag`: not available: it gives `Bag<u16>`"
    And `out/native.md` has the line "- method `stall::Stock::size`: offered as `(&Stock<T>) -> usize`"
    And `out/native.md` has the line "- function `stall::unpacked`: not available: a native module cannot return `stall::back::Crate`: the crate has no public name for the type"
    And `out/native.md` has the line "- function `stall::empty`: not available: a native module cannot take `Basket` for itself beside `Option<u32>`: a wrong value there would destroy the object"
    And `out/native.md` has the line "- function `stall::mark`: not available: a native module cannot have several signatures with objects"
    And `out/native.md` has the line "- function `stall::keep`: not available: a native module cannot take `Basket` for itself beside `&str`: a wrong value there would destroy the object"
    And `out/native.md` has the line "| not in it, for what it cannot do with objects | 5 |"
    And the package builds with `out/native.rs` as its library

  Scenario: Objects and their methods can differ between systems
    Given a Rust crate `depot` containing:
      """
      mod store {
          #[cfg(not(windows))]
          pub struct Crate;
          #[cfg(windows)]
          pub struct Pallet;
      }
      #[cfg(not(windows))]
      pub use store::Crate as Load;
      #[cfg(windows)]
      pub use store::Pallet as Load;
      impl Load {
          pub fn new() -> Self { Self }
          #[cfg(target_os = "linux")]
          pub fn lid(&self) -> u32 { 1 }
      }
      #[cfg(target_os = "linux")]
      pub struct Frog;
      #[cfg(target_os = "linux")]
      impl Frog {
          pub fn new() -> Self { Frog }
          pub fn jumps(&self) -> u32 { 2 }
      }
      """
    And a package that uses `depot`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out --target x86_64-unknown-linux-gnu --target x86_64-pc-windows-msvc depot` in this folder
    Then `out/native.rs` has the line "    const NAME: &'static str = "Crate";"
    And `out/native.rs` has the line "    const NAME: &'static str = "Pallet";"
    And `out/native.rs` has the line "        #[cfg(target_os = "linux")] let methods = methods.add("lid", |a0: &Held<::depot::Load>| -> u32 { ::depot::Load::lid(&a0.0) });"
    And `out/native.rs` has the line "        #[cfg(target_os = "windows")] let methods = methods.add("lid", |_: &Held<::depot::Load>| ::neoc_module::Refusal("scripts only get it on linux"));"
    And `out/native.rs` has the line "impl ::neoc_module::ScriptObject for Held<::depot::Frog> {"
    And the package builds with `out/native.rs` as its library

  Scenario: Loops can differ between systems
    Given a Rust crate `depot` containing:
      """
      pub struct Shed;
      impl Shed {
          pub fn new() -> Self { Shed }
      }
      #[cfg(target_os = "linux")]
      impl<'a> IntoIterator for &'a Shed {
          type Item = u32;
          type IntoIter = std::ops::Range<u32>;
          fn into_iter(self) -> Self::IntoIter { 0..1 }
      }
      #[cfg(windows)]
      impl<'a> IntoIterator for &'a Shed {
          type Item = &'a str;
          type IntoIter = std::option::IntoIter<&'a str>;
          fn into_iter(self) -> Self::IntoIter { Some("shelf").into_iter() }
      }
      """
    And a package that uses `depot`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out --target x86_64-unknown-linux-gnu --target x86_64-pc-windows-msvc depot` in this folder
    Then `out/native.rs` has the line "        #[cfg(target_os = "linux")] let methods = methods.iterable(|result| result);"
    And `out/native.rs` has the line "        #[cfg(target_os = "windows")] let methods = methods.iterable(::neoc_module::copied);"
    And the package builds with `out/native.rs` as its library

  Scenario: A container of a crate is in a native module
    Given a Rust crate `stall` containing:
      """
      use std::collections::{BTreeMap, btree_map};
      pub struct Prices<K, V>(BTreeMap<K, V>);
      impl<K: Ord, V: Clone> Prices<K, V> {
          pub fn new() -> Self { Prices(BTreeMap::new()) }
          pub fn set(&mut self, item: K, price: V) -> Option<V> { self.0.insert(item, price) }
          pub fn cheapest(&self) -> Option<(&K, &V)> { self.0.first_key_value() }
          pub fn keep(&mut self, item: K, price: Option<V>) {}
      }
      impl<'a, K, V> IntoIterator for &'a Prices<K, V> {
          type Item = (&'a K, &'a V);
          type IntoIter = btree_map::Iter<'a, K, V>;
          fn into_iter(self) -> Self::IntoIter { self.0.iter() }
      }
      """
    And a package that uses `stall`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out stall` in this folder
    Then `out/native.md` has the line "- struct `stall::Prices`: a table, and a loop over a value gives `(&K, &V)`"
    And `out/native.md` has the line "- method `stall::Prices::cheapest`: offered as `(&Prices<K, V>) -> Option<(&K, &V)>`"
    And `out/native.md` has the line "- method `stall::Prices::keep`: not available: a native module cannot take `Option<V>`"
    And `out/native.luau` has the line "    ["@type"]: "stall::Prices in the native module of stall","
    When the package runs `main.luau` with `out/native.rs` as its native module:
      """
      local stall = require("./module/native")
      local prices = stall.Prices.new()
      prices:set("plums", 3)
      prices:set("pears", 2)
      print(prices:cheapest())
      for item, price in prices do
          print(item, price)
      end
      print(pcall(prices.set, prices, 0 / 0, 1))
      """
    Then it prints:
      """
      pears	2
      pears	2
      plums	3
      false	invalid argument #2 to 'set' (NaN cannot be compared)
      """

  Scenario: A function that only takes a value takes any
    Given a Rust crate `stall` containing:
      """
      use std::sync::atomic::{AtomicU32, Ordering};
      static OPEN: AtomicU32 = AtomicU32::new(0);
      pub struct Crate;
      impl Crate {
          pub fn new() -> Self { OPEN.fetch_add(1, Ordering::Relaxed); Crate }
          pub fn weight(&self) -> u32 { 3 }
      }
      impl Drop for Crate { fn drop(&mut self) { OPEN.fetch_sub(1, Ordering::Relaxed); } }
      pub fn open() -> u32 { OPEN.load(Ordering::Relaxed) }
      pub fn discard<T>(value: T) { drop(value); }
      pub fn leak<T>(value: T) { std::mem::forget(value); }
      pub fn swap<T>(value: T, at: Option<u32>) {}
      """
    And a package that uses `stall`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out stall` in this folder
    Then `out/native.md` has the line "- function `stall::discard`: offered as `(T) -> ()`"
    And `out/native.md` has the line "- function `stall::leak`: offered as `(T) -> ()`"
    And `out/native.md` has the line "- function `stall::swap`: not available: a native module cannot take `T` for itself beside `Option<u32>`: a wrong value there would destroy the object"
    When the package runs `main.luau` with `out/native.rs` as its native module:
      """
      local stall = require("./module/native")
      local fruit = { "pear" }
      stall.discard(fruit)
      stall.discard(nil)
      print(fruit[1])
      local one, other = stall.Crate.new(), stall.Crate.new()
      stall.discard(one)
      print(stall.open())
      stall.leak(other)
      print(stall.open())
      print(pcall(other.weight, other))
      """
    Then it prints:
      """
      pear
      1
      1
      false	invalid argument #1 to 'weight' (the Crate is gone, 'leak' took it)
      """

  Scenario: What a script chooses does not take a signature from a function
    Given a Rust crate `stall` containing:
      """
      pub use std::vec::Vec;
      pub fn is_among<T: PartialEq>(one: T, all: Vec<T>) -> bool { all.contains(&one) }
      pub fn beside<T: PartialEq>(one: T, all: Vec<T>) -> (usize, usize) { (all.iter().filter(|of| **of == one).count(), all.len()) }
      """
    And a package that uses `stall`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out stall` in this folder
    Then `out/native.md` has the line "- function `stall::is_among`: offered as `(&str, Vec<&str>) -> bool`"
    And `out/native.md` has the line "- function `stall::beside`: offered as `(&str, Vec<&str>) -> (usize, usize)`"
    And `out/native.md` has the line "  - not `(T, Vec<T>) -> bool`: a native module cannot have what a script chooses beside the other signatures of this function"
    And `out/native.luau` has the line "    ["@type"]: "alloc::vec::Vec in the native module of stall","
    And the package builds with `out/native.rs` as its library

  Scenario: The library of a crate with the name of its wrapper compiles
    Given a Rust crate `Held` containing:
      """
      pub fn count() -> u32 { 1 }
      pub struct Basket;
      impl Basket {
          pub fn new() -> Self { Basket }
          pub fn into_count(self) -> u32 { 1 }
          pub fn is_empty(&self) -> bool { true }
      }
      """
    And a package that uses `Held`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out Held` in this folder
    Then `out/native.md` has the line "- function `Held::count`: offered as `() -> u32`"
    And `out/native.md` has the line "- method `Held::Basket::into_count`: offered as `(Basket) -> u32`"
    And the package builds with `out/native.rs` as its library

  Scenario: The library of a crate with a global allocator has no other
    A library has one global allocator. So it cannot install the one of `neoc-module`, which counts for `neoc` what the library holds.

    Given a Rust crate `shop` containing:
      """
      use std::alloc::System;
      #[global_allocator]
      static ALLOCATOR: System = System;
      pub fn count() -> u32 { 1 }
      """
    And a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "The library has the global allocator of a crate that it uses, so `neoc` collects its objects in time only if that one is wrapped in `neoc_module::Counting`."
    And the package builds with `out/native.rs` as its library

  Scenario: A crate with a global allocator only in release builds is planned for a release
    Without `--release`, `module-bindgen` sees the crate without its allocator, and the library has two in a release build.

    Given a Rust crate `shop` containing:
      """
      #[cfg(not(debug_assertions))]
      #[global_allocator]
      static ALLOCATOR: std::alloc::System = std::alloc::System;
      pub fn count() -> u32 { 1 }
      """
    And a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out --release shop` in this folder
    Then `out/native.md` has the line "The library has the global allocator of a crate that it uses, so `neoc` collects its objects in time only if that one is wrapped in `neoc_module::Counting`."
    And the package builds with `out/native.rs` as its library for a release

  Scenario: A crate wraps its global allocator, so that `neoc` sees what it holds
    Given a Rust crate `shop` that uses `neoc-module`, containing:
      """
      use std::alloc::System;
      #[global_allocator]
      static ALLOCATOR: neoc_module::Counting<System> = neoc_module::Counting(System);
      pub fn count() -> u32 { 1 }
      """
    And a package that uses `shop`, `luau-vm` and `neoc-module`
    And the dependencies of `shop` have `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then the package builds with `out/native.rs` as its library

  Scenario: The standard library of Rust is planned as any other crate
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out std` in this folder
    Then `out/native.md` has the line "- function `std::cmp::min`: offered as `(&str, &str) -> &str`"
    And `out/native.md` has the line "- function `std::cmp::max`: offered as `(&str, &str) -> &str`"
    And `out/native.md` has the line "- method `std::primitive::u32::overflowing_add`: offered as `(u32, u32) -> (u32, bool)`"

  Scenario: The library of a crate that Rust does not name by itself compiles
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out alloc` in this folder
    Then it writes `native.luau`, `native.md` and `native.rs` into `out`
    And the package builds with `out/native.rs` as its library

  Scenario Outline: The library compiles in a package that gives no edition
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package gives no edition
    And the package has a folder `out`
    When I run `module-bindgen --native out <crate>` in this folder
    Then the package builds with `out/native.rs` as its library

    Examples:
      | crate |
      | shop  |
      | std   |

  Scenario: A `neoc-module` that lacks what the functions use is an error
    Given a Rust crate `neoc_module` containing:
      """
      pub trait Argument {}
      pub trait Value {}
      pub struct Module;
      impl Module {
          pub fn new() -> Self { Module }
          pub fn function<F>(self, _: &str, _: F) -> Self { self }
      }
      """
    When I ask for a native module of `shop` with that `neoc_module`
    Then it fails with "`Coded`"
    And the folder `out` is empty

  Scenario: Only a native module needs `neoc-module`
    Given a package that uses `shop` and `luau-vm`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then it fails with "a native module needs the package to use `neoc-module`"
    And the folder `out` is empty
    When I run `module-bindgen --bindings shop` in this folder
    Then the bindings do not mention "neoc_module"

  Scenario: The folder for a native module must be there
    Given a package that uses `shop` and `luau-vm`
    When I run `module-bindgen --native nowhere shop` in this folder
    Then it fails with "`nowhere` is not a folder"

  Rule: One native module is for several systems

    With `--target TARGET` before the crate, once for each system, the module is for those systems. Where they differ,
    `native.rs` says with `#[cfg(..)]` which system has what, and `native.luau` says it in words.

    Background:
      Given a Rust crate `shop` containing:
        """
        #[cfg(target_os = "linux")]
        pub fn graft() -> u32 { 1 }
        pub mod pond {
            #[cfg(target_os = "linux")]
            pub fn frogs() -> u32 { 7 }
        }
        pub trait Measure { type Size; fn measure(self) -> Self::Size; }
        impl Measure for f64 { type Size = u32; fn measure(self) -> u32 { 1 } }
        #[cfg(target_os = "linux")]
        impl Measure for &str { type Size = ((u32, u32), u32); fn measure(self) -> ((u32, u32), u32) { ((1, 2), 3) } }
        pub struct Stamp;
        #[cfg(windows)]
        impl Measure for &str { type Size = Option<Stamp>; fn measure(self) -> Option<Stamp> { None } }
        pub fn measure<T: Measure>(value: T) -> T::Size { value.measure() }
        """
      And a package that uses `shop`, `luau-vm` and `neoc-module`
      And the package has a folder `out`

    Scenario: A function that only some systems have keeps its name on the others
      When I run `module-bindgen --native out --target x86_64-unknown-linux-gnu --target x86_64-pc-windows-msvc shop` in this folder
      Then it writes `native.luau`, `native.md` and `native.rs` into `out`
      And it says on stderr "functions of `shop` in the native module: 3, not in it: 1."
      And `out/native.rs` has the line "    #[cfg(target_os = "linux")] let module = module.function("graft", || -> u32 { ::shop::graft() });"
      And `out/native.rs` has the line "    #[cfg(target_os = "windows")] let module = module.function("graft", || ::neoc_module::Refusal("scripts only get it on linux"));"
      And `out/native.rs` has the line "        #[cfg(target_os = "windows")] let module = module.function("frogs", || ::neoc_module::Refusal("scripts only get it on linux"));"
      And `out/native.luau` has the line "    --- Scripts only get it on linux."
      And the package builds with `out/native.rs` as its library

    Scenario: The report lists each signature that the bindings have and the native module has not
      When I run `module-bindgen --native out --target x86_64-unknown-linux-gnu --target x86_64-pc-windows-msvc shop` in this folder
      Then `out/native.md` has the line "| of the bindings | 5 |"
      And `out/native.md` has the line "| of the native module | 3 |"
      And `out/native.md` has the line "| not in it, for several results | 1 |"
      And `out/native.md` has the line "| not in it, for what it cannot do with objects | 1 |"
      And `out/native.md` has the line "- `shop::measure` `(&str) -> ((u32, u32), u32)`: a native module cannot have several results beside the other signatures of this function (only on linux)"
      And `out/native.md` has the line "- `shop::measure` `(&str) -> Option<Stamp>`: a native module cannot have an object in an `Option` beside the other signatures of this function (only on windows)"

    Scenario: A system without its std is an error
      The system is one of tier 3, for which rustup has no std. So the scenario does not depend on which ones are installed.

      When I run `module-bindgen --native out --target x86_64-unknown-openbsd shop` in this folder
      Then it fails with "there is no std for `x86_64-unknown-openbsd` here"
      And the folder `out` is empty

    Scenario: A system can only be named once
      When I run `module-bindgen --native out --target x86_64-unknown-linux-gnu --target x86_64-unknown-linux-gnu shop` in this folder
      Then it fails with "two plans are for linux with x86_64"
      And the folder `out` is empty

  Rule: A package can leave out what it does not want to offer
    Such as what ends the program of the user, or waits for what never comes. The package's `Cargo.toml` names each function
    and loop by the path that the report has, without the `r#` of a keyword, and says why in one line:
    `[package.metadata.module-bindgen.functions-left-out]` for functions, constructors and methods, and
    `[package.metadata.module-bindgen.loops-left-out]` for loops over the values of a type. The library, its types and the
    report then do not have them, and the report gives the reason. A function goes under all of its paths on a system, such
    as the one that a type alias gives it too. Where the module could not have it anyway, the report says that too. The
    package can offer something of its own under the name, in Luau.

    A module is for several systems, and each can give an item another path. The generator does not guess which function of
    one system another one has: each path has to lead to a function, or to a loop, on every system of the module. Where only
    some have it, the entry is a table that names them as the report does, such as
    `{ reason = "..", only-on = ["windows", "linux with x86_64"] }`, and other paths cover the others. A path that leads
    nowhere on a system that the entry is for is an error, and so is one that leads somewhere on a system that the entry is
    not for. So a new version of the crate or a mistake does not offer what was to be left out.

    Background:
      Given a Rust crate `shop` containing:
        """
        pub fn exit(status: i32) { std::process::exit(status) }
        pub fn price(fruit: &str) -> usize { fruit.len() }
        pub struct Basket(u32);
        impl Basket {
            pub fn new() -> Self { Self(2) }
            pub fn full() -> Self { Self(9) }
            pub fn count(&self) -> u32 { self.0 }
            pub fn empty(&mut self) { self.0 = 0 }
        }
        impl<'a> IntoIterator for &'a Basket {
            type Item = u32;
            type IntoIter = std::ops::Range<u32>;
            fn into_iter(self) -> Self::IntoIter { 0..self.0 }
        }
        pub struct Tray<T>(Vec<T>);
        impl<T> Tray<T> {
            pub fn new() -> Self { Self(Vec::new()) }
            pub fn size(&self) -> usize { self.0.len() }
            pub fn most() -> u32 { 64 }
        }
        pub type Small = Tray<u8>;
        #[cfg(windows)]
        pub fn drive() -> u32 { 3 }
        """
      And a package that uses `shop`, `luau-vm` and `neoc-module`
      And the package has a folder `out`

    Scenario: What a package leaves out is not in the library, its types or the report
      Given the package leaves out:
        """
        [package.metadata.module-bindgen.functions-left-out]
        "shop::exit" = "it would end the program of the user"
        "shop::Basket::full" = "a basket starts with 2"
        "shop::Basket::empty" = "a basket keeps what it has"

        [package.metadata.module-bindgen.loops-left-out]
        "shop::Basket" = "scripts only count them"
        """
      When I run `module-bindgen --native out shop` in this folder
      Then `out/native.md` has the line "- function `shop::exit`: not available: the package leaves it out: it would end the program of the user"
      And `out/native.md` has the line "- associated function `shop::Basket::full`: not available: the package leaves it out: a basket starts with 2"
      And `out/native.md` has the line "- method `shop::Basket::empty`: not available: the package leaves it out: a basket keeps what it has"
      And `out/native.md` has the line "- struct `shop::Basket`: a table, without loops over a value: the package leaves it out: scripts only count them"
      And `out/native.md` has the line "| not in it, left out by the package | 3 |"
      And `out/native.md` has the line "- function `shop::price`: offered as `(&str) -> usize`"
      And `out/native.rs` does not mention "::shop::exit"
      And `out/native.rs` does not mention "::shop::Basket::full"
      And `out/native.rs` does not mention "::shop::Basket::empty"
      And `out/native.rs` does not mention "iterable"
      And `out/native.luau` does not mention "exit:"
      And `out/native.luau` does not mention "full:"
      And `out/native.luau` does not mention "empty:"
      And `out/native.luau` does not mention "__iter"
      When the package runs `main.luau` with `out/native.rs` as its native module:
        """
        local shop = require("./module/native")
        print(shop.exit, shop.Basket.full, shop.Basket.empty)
        local basket = shop.Basket.new()
        print(shop.price("pear"), basket:count())
        print(pcall(function() return basket:empty() end) == false)
        print(pcall(function() for _ in basket do end end) == false)
        """
      Then it prints:
        """
        nil	nil	nil
        4	2
        true
        true
        """

    Scenario: A function is left out under the path of a type alias too
      Nothing says what `T` of `Tray` is, so only the alias offers `most`. It is the same function.

      Given the package leaves out:
        """
        [package.metadata.module-bindgen.functions-left-out]
        "shop::Tray::most" = "nobody fills a tray"
        """
      When I run `module-bindgen --native out shop` in this folder
      Then `out/native.md` has the line "- associated function `shop::Small::most`: not available: the package leaves it out: nobody fills a tray"
      And `out/native.rs` does not mention "::most("

    Scenario: A name that the crate does not have is an error
      Given the package leaves out:
        """
        [package.metadata.module-bindgen.functions-left-out]
        "shop::quit" = "there was such a function once"

        [package.metadata.module-bindgen.loops-left-out]
        "shop::Tray" = "it never had a loop"
        """
      When I run `module-bindgen --native out shop` in this folder
      Then it fails with "there is no function `shop::quit` to leave out: `module-bindgen CRATE` prints the paths"
      And it says on stderr "scripts cannot loop over `shop::Tray`, so there is no loop to leave out"
      And the folder `out` is empty

    Scenario: A function that only one of the systems has can be left out
      Given the package leaves out:
        """
        [package.metadata.module-bindgen.functions-left-out]
        "shop::drive" = "scripts have no drives"
        """
      When I run `module-bindgen --native out --target x86_64-unknown-linux-gnu --target x86_64-pc-windows-msvc shop` in this folder
      Then it fails with "there is no function `shop::drive` to leave out on linux: say with `only-on` which systems have it, and add an entry for its path there if it has another"
      And the folder `out` is empty
      Given the package leaves out:
        """
        [package.metadata.module-bindgen.functions-left-out]
        "shop::drive" = { reason = "scripts have no drives", only-on = ["windows"] }
        """
      When I run `module-bindgen --native out --target x86_64-unknown-linux-gnu --target x86_64-pc-windows-msvc shop` in this folder
      Then `out/native.md` has the line "- function `shop::drive`: not available: the package leaves it out: scripts have no drives (only on windows)"
      And `out/native.rs` does not mention "drive"

    Scenario: A system that has the function and that `only-on` does not name is an error
      Given the package leaves out:
        """
        [package.metadata.module-bindgen.functions-left-out]
        "shop::exit" = { reason = "it would end the program of the user", only-on = ["windows"] }
        """
      When I run `module-bindgen --native out --target x86_64-unknown-linux-gnu --target x86_64-pc-windows-msvc shop` in this folder
      Then it fails with "`shop::exit` is on linux too, which its `only-on` does not name"
      And the folder `out` is empty

    Scenario: A function goes under all of the names that a system has for it
      Windows has `exit` under `close` too, which comes first in the alphabet.

      Given a Rust crate `shop` containing:
        """
        pub fn exit() {}
        #[cfg(windows)]
        pub use exit as close;
        """
      And the package leaves out:
        """
        [package.metadata.module-bindgen.functions-left-out]
        "shop::exit" = "no exit"
        """
      When I run `module-bindgen --native out --target x86_64-unknown-linux-gnu --target x86_64-pc-windows-msvc shop` in this folder
      Then `out/native.md` has the line "- function `shop::exit`: not available: the package leaves it out: no exit (only on linux)"
      And `out/native.md` has the line "- function `shop::close`: not available: the package leaves it out: no exit (only on windows)"
      And `out/native.rs` does not mention "::exit("
      And `out/native.rs` does not mention "::close("

    Scenario: Where each system has another path, each path is named with its systems
      The modules have other names on Windows, `c_long` gives its handle another one, and `Door` is an alias there, whose
      functions and loop are under the name of its type. With the paths of Linux alone, nothing is written.

      Given a Rust crate `shop` containing:
        """
        #[cfg(not(windows))]
        pub mod unix {
            pub fn exit() {}
            pub fn stay() {}
        }
        #[cfg(not(windows))]
        pub use unix as system;
        #[cfg(windows)]
        pub mod nt {
            pub fn exit() {}
            pub fn stay() {}
        }
        #[cfg(windows)]
        pub use nt as system;
        mod inner {
            pub struct Handle<T>(T);
            impl Handle<std::os::raw::c_long> {
                pub fn new() -> Self { Self(1) }
                pub fn close() {}
            }
            impl Handle<bool> {
                pub fn shut() {}
            }
        }
        #[cfg(not(windows))]
        pub use inner::Handle as UnixHandle;
        #[cfg(windows)]
        pub use inner::Handle as WinHandle;
        pub trait Backend { type Door; }
        #[cfg(windows)]
        pub struct Windows;
        #[cfg(windows)]
        pub struct WinDoor(u32);
        #[cfg(windows)]
        impl WinDoor {
            pub fn new() -> Self { Self(1) }
            pub fn lock(&mut self) { self.0 = 0 }
        }
        #[cfg(windows)]
        impl<'a> IntoIterator for &'a WinDoor {
            type Item = u32;
            type IntoIter = std::ops::Range<u32>;
            fn into_iter(self) -> Self::IntoIter { 0..self.0 }
        }
        #[cfg(windows)]
        impl Backend for Windows { type Door = WinDoor; }
        #[cfg(windows)]
        pub type Door = <Windows as Backend>::Door;
        #[cfg(not(windows))]
        pub struct Door(u32);
        #[cfg(not(windows))]
        impl Door {
            pub fn new() -> Self { Self(1) }
            pub fn lock(&mut self) { self.0 = 0 }
        }
        #[cfg(not(windows))]
        impl<'a> IntoIterator for &'a Door {
            type Item = u32;
            type IntoIter = std::ops::Range<u32>;
            fn into_iter(self) -> Self::IntoIter { 0..self.0 }
        }
        """
      And the package leaves out:
        """
        [package.metadata.module-bindgen.functions-left-out]
        "shop::system::exit" = "no exit"
        "shop::UnixHandle::close" = "a handle stays open"
        "shop::Door::lock" = "a door stays open"

        [package.metadata.module-bindgen.loops-left-out]
        "shop::Door" = "a door only opens"
        """
      When I run `module-bindgen --native out --target x86_64-unknown-linux-gnu --target x86_64-pc-windows-msvc shop` in this folder
      Then it fails with "there is no function `shop::system::exit` to leave out on windows: say with `only-on` which systems have it, and add an entry for its path there if it has another"
      And it says on stderr "there is no function `shop::UnixHandle::close` to leave out on windows: say with `only-on` which systems have it, and add an entry for its path there if it has another"
      And it says on stderr "there is no function `shop::Door::lock` to leave out on windows: say with `only-on` which systems have it, and add an entry for its path there if it has another"
      And it says on stderr "scripts cannot loop over `shop::Door` on windows: say with `only-on` which systems have it, and add an entry for its path there if it has another"
      And the folder `out` is empty
      Given the package leaves out:
        """
        [package.metadata.module-bindgen.functions-left-out]
        "shop::system::exit" = { reason = "no exit", only-on = ["linux"] }
        "shop::nt::exit" = { reason = "no exit", only-on = ["windows"] }
        "shop::UnixHandle::close" = { reason = "a handle stays open", only-on = ["linux"] }
        "shop::WinHandle::close" = { reason = "a handle stays open", only-on = ["windows"] }
        "shop::Door::lock" = { reason = "a door stays open", only-on = ["linux"] }
        "shop::WinDoor::lock" = { reason = "a door stays open", only-on = ["windows"] }

        [package.metadata.module-bindgen.loops-left-out]
        "shop::Door" = { reason = "a door only opens", only-on = ["linux"] }
        "shop::WinDoor" = { reason = "a door only opens", only-on = ["windows"] }
        """
      When I run `module-bindgen --native out --target x86_64-unknown-linux-gnu --target x86_64-pc-windows-msvc shop` in this folder
      Then `out/native.md` has the line "- function `shop::system::exit`: not available: the package leaves it out: no exit (only on linux)"
      And `out/native.md` has the line "- associated function `shop::UnixHandle::close`: not available: the package leaves it out: a handle stays open (only on linux)"
      And `out/native.md` has the line "- method `shop::Door::lock`: not available: the package leaves it out: a door stays open (only on linux)"
      And `out/native.md` has the line "- struct `shop::Door`: a table, without loops over a value: the package leaves it out: a door only opens (only on linux)"
      And `out/native.md` has the line "- function `shop::nt::exit`: not available: the package leaves it out: no exit (only on windows)"
      And `out/native.md` has the line "- associated function `shop::WinHandle::close`: not available: the package leaves it out: a handle stays open (only on windows)"
      And `out/native.md` has the line "- method `shop::WinDoor::lock`: not available: the package leaves it out: a door stays open (only on windows)"
      And `out/native.md` has the line "- struct `shop::WinDoor`: a table, without loops over a value: the package leaves it out: a door only opens (only on windows)"
      And `out/native.md` has a line that begins with "- function `shop::system::stay`: offered as "
      And `out/native.md` has a line that begins with "- function `shop::nt::stay`: offered as "
      And `out/native.md` has a line that begins with "- associated function `shop::UnixHandle::shut`: offered as "
      And `out/native.md` has a line that begins with "- associated function `shop::WinHandle::shut`: offered as "
      And `out/native.md` has a line that begins with "- associated function `shop::Door::new`: offered as "
      And `out/native.md` has a line that begins with "- associated function `shop::WinDoor::new`: offered as "
      And `out/native.rs` does not mention "::exit("
      And `out/native.rs` does not mention "::close("
      And `out/native.rs` does not mention "::lock("
      And `out/native.rs` does not mention "iterable"

    Scenario: A function that two entries name has both reasons
      Given the package leaves out:
        """
        [package.metadata.module-bindgen.functions-left-out]
        "shop::Tray::most" = "nobody fills a tray"
        "shop::Small::most" = "a small tray has no limit"
        """
      When I run `module-bindgen --native out shop` in this folder
      Then `out/native.md` has the line "- associated function `shop::Small::most`: not available: the package leaves it out: a small tray has no limit; nobody fills a tray"

    Scenario: The report also says why the module could not have what is left out
      Given a Rust crate `shop` containing:
        """
        pub unsafe fn raw() {}
        """
      And the package leaves out:
        """
        [package.metadata.module-bindgen.functions-left-out]
        "shop::raw" = "scripts have no use for it"
        """
      When I run `module-bindgen --native out shop` in this folder
      Then `out/native.md` has a line that begins with "- function `shop::raw`: not available: the package leaves it out: scripts have no use for it. It could not be offered anyway: "
      And `out/native.md` does not mention "| not in it, left out by the package |"

    Scenario: A key that means nothing is an error
      Given the package leaves out:
        """
        [package.metadata.module-bindgen.function-left-out]
        "shop::exit" = "a missing letter"
        """
      When I run `module-bindgen --native out shop` in this folder
      Then it fails with "`package.metadata.module-bindgen` cannot have `function-left-out`"
      And the folder `out` is empty

    Scenario: Without a reason, nothing is left out
      Given the package leaves out:
        """
        [package.metadata.module-bindgen.functions-left-out]
        "shop::exit" = ""
        """
      When I run `module-bindgen --native out shop` in this folder
      Then it fails with "needs a reason, which is a text of one line"
      And the folder `out` is empty

    @serial
    Scenario: What `neoc` changes in the standard library can be left out of its native module
      Given the package leaves out:
        """
        [package.metadata.module-bindgen.functions-left-out]
        "std::boxed::Box::into_non_null" = "the memory of its value would never be free again"
        "std::boxed::Box::into_non_null_with_allocator" = "the memory of its value would never be free again"
        "std::mem::ManuallyDrop::new" = "the memory of its value would never be free again"
        "std::mem::MaybeUninit::new" = "the memory of its value would never be free again"
        "std::mem::forget" = "the memory of its value would never be free again"
        "std::process::abort" = "it would lose what the script has printed"
        "std::process::exit" = "it would lose what the script has printed"
        "std::sync::Barrier::wait" = "nothing could wake the script again"
        "std::sync::Once::wait" = "nothing could wake the script again"
        "std::sync::Once::wait_force" = "nothing could wake the script again"
        "std::sync::OnceLock::wait" = "nothing could wake the script again"
        "std::sync::mpsc::Receiver::recv" = "nothing is sent while it waits, use `try_recv`"
        "std::sync::mpsc::Receiver::recv_timeout" = "nothing is sent while it waits, use `try_recv`"
        "std::sync::mpsc::sync_channel" = "it aborts the program if there is too little memory, use `channel`"
        "std::thread::park" = "nothing could wake the script again"

        [package.metadata.module-bindgen.loops-left-out]
        "std::sync::mpsc::Receiver" = "a loop could wait for ever"
        """
      When I run `module-bindgen --native out std` in this folder
      Then it writes `native.luau`, `native.md` and `native.rs` into `out`
      And `out/native.md` has a line that begins with "- associated function `std::boxed::Box::into_non_null`: not available: the package leaves it out: "
      And `out/native.md` has a line that begins with "- function `std::process::exit`: not available: the package leaves it out: "
      And `out/native.md` has a line that begins with "- function `std::process::abort`: not available: the package leaves it out: it would lose what the script has printed. It could not be offered anyway: "
      And `out/native.md` has the line "- struct `std::sync::mpsc::Receiver`: a table, without loops over a value: the package leaves it out: a loop could wait for ever"
      And `out/native.rs` does not mention "::into_non_null"
      And `out/native.rs` does not mention "::ManuallyDrop::new("
      And `out/native.rs` does not mention "::MaybeUninit::new("
      And `out/native.rs` does not mention "::mem::forget("
      And `out/native.rs` does not mention "::process::abort("
      And `out/native.rs` does not mention "::process::exit("
      And `out/native.rs` does not mention "::Barrier::wait("
      And `out/native.rs` does not mention "::Once::wait("
      And `out/native.rs` does not mention "::Once::wait_force("
      And `out/native.rs` does not mention "::OnceLock::wait("
      And `out/native.rs` does not mention "::Receiver::recv("
      And `out/native.rs` does not mention "::Receiver::recv_timeout("
      And `out/native.rs` does not mention "::mpsc::sync_channel("
      And `out/native.rs` does not mention "::thread::park("
