@module-bindgen
Feature: Make a native module from a crate
  As a Rust developer
  I want to offer a crate to users of `neoc` without writing the native module myself
  So that they can install it, and I see what it does not have

  `module-bindgen --native FOLDER CRATE` writes three files into the folder, from the plan that the bindings and the report
  come from: `native.rs`, the source of the library, which uses `neoc-module`, `native.luau`, the types of its functions,
  and `native.md`, the report. A native module carries less than bindings do, and the report says for each item why it is
  not there. Nothing gets the type `any` in its place.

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
    And it says on stderr "functions of `shop` in the native module: 2, not in it: 7."
    And `out/native.rs` has the line "::neoc_module::export!(|| ::neoc_module::Module::new()"

  Scenario: The report says why a native module does not have an item
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "- function `shop::label`: offered as `(&str) -> &str`"
    And `out/native.md` has the line "- struct `shop::Basket`: not available: a native module has no function in it"
    And `out/native.md` has the line "- associated function `shop::Basket::new`: not available: a native module cannot return `Basket`"
    And `out/native.md` has the line "- method `shop::Basket::count`: not available: a native module cannot take `&Basket`"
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
