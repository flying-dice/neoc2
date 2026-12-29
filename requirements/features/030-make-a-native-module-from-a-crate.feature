@module-bindgen
Feature: Make a native module from a crate
  As a Rust developer
  I want to offer a crate to users of `neoc` without writing the native module myself
  So that they can install it, and I see what it does not have

  `module-bindgen --native FOLDER CRATE` writes three files into the folder, from the plan that the bindings and the report
  come from: `native.rs`, the source of the library, which uses `neoc-module`, `native.luau`, the types of its functions,
  and `native.md`, the report. A native module carries less than bindings do, and the report says for each item why it is
  not there. Nothing gets the type `any` in its place.

  Scripts hold values of the crate's types as objects, as with bindings, if the crate has a public name for the type and each of its
  type parameters has a default. Their methods are the functions in the table of the type that take such a value first.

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
      pub fn joined(words: Vec<&str>) -> String { words.join(" ") }
      pub async fn ripen(days: u32) -> u32 { days + 1 }
      """

  Scenario: The command writes the source, the types and the report of a native module
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then it writes `native.luau`, `native.md` and `native.rs` into `out`
    And it says on stderr "functions of `shop` in the native module: 4, not in it: 5."
    And `out/native.rs` has the line "::neoc_module::export!(|| ::neoc_module::Module::new()"

  Scenario: The report says why a native module does not have an item
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "- function `shop::label`: offered as `(&str) -> &str`"
    And `out/native.md` has the line "- struct `shop::Basket`: a table"
    And `out/native.md` has the line "- associated function `shop::Basket::new`: offered as `() -> Basket`"
    And `out/native.md` has the line "- method `shop::Basket::count`: offered as `(&Basket) -> usize`"
    And `out/native.md` has the line "- function `shop::describe`: not available: a native module has one signature for each function"
    And `out/native.md` has the line "- function `shop::halves`: not available: a native module cannot return `(&str, &str)`"
    And `out/native.md` has the line "- function `shop::days_left`: not available: a native module cannot return `Option<u32>`"
    And `out/native.md` has the line "- function `shop::joined`: not available: a native module cannot take `Vec<&str>`"
    And `out/native.md` has the line "- function `shop::ripen`: not available: a native module cannot run an `async` function"

  Scenario: Luau's checker finds a mistake before a script runs
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    And a file `right.luau` containing:
      """
      --!strict
      local shop = require("./package/out/native")
      local label: string = shop.label("pears")
      local count: shop.u64 = shop.sales.count()
      print(label, count)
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
      """
    And a package that uses `stall`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out stall` in this folder
    Then `out/native.md` has the line "- struct `stall::Basket`: not available: a native module has no function in it"
    And `out/native.md` has the line "- struct `stall::Stamp`: not available: a native module has no function in it, but scripts can hold its values"
    And `out/native.md` has the line "- function `stall::pick`: not available: a native module cannot return `Option<Basket>`"
    And `out/native.md` has the line "- associated function `stall::Bag::new`: offered as `() -> Bag`"
    And `out/native.md` has the line "- function `stall::large_bag`: not available: it gives `Bag<u16>`"
    And `out/native.md` has the line "- method `stall::Stock::size`: not available: a native module cannot take `&Stock<T>`: what is in it has a type of `luau-vm`, which no library has"
    And `out/native.md` has the line "- function `stall::unpacked`: not available: a native module cannot return `stall::back::Crate`: the crate has no public name for the type"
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

  Scenario: The standard library of Rust is planned as any other crate
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out std` in this folder
    Then `out/native.md` has the line "- function `std::cmp::min`: offered as `(&str, &str) -> &str`"
    And `out/native.md` has the line "- function `std::cmp::max`: offered as `(&str, &str) -> &str`"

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
