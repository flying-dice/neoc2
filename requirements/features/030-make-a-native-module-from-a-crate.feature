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
      pub fn seconds(days: u32) -> Option<u64> { days.checked_add(1).map(u64::from) }
      pub trait Measure { type Size; fn measure(self) -> Self::Size; }
      impl Measure for f64 { type Size = u32; fn measure(self) -> u32 { 1 } }
      impl Measure for &str { type Size = (u32, u32); fn measure(self) -> (u32, u32) { (1, 2) } }
      pub fn measure<T: Measure>(value: T) -> T::Size { value.measure() }
      pub trait Weigh { type Weight; fn weigh(self) -> Self::Weight; }
      impl Weigh for f64 { type Weight = u32; fn weigh(self) -> u32 { 1 } }
      impl Weigh for &str { type Weight = u64; fn weigh(self) -> u64 { 2 } }
      pub fn weigh<T: Weigh>(value: T) -> T::Weight { value.weigh() }
      """

  Scenario: The command writes the source, the types and the report of a native module
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then it writes `native.luau`, `native.md` and `native.rs` into `out`
    And it says on stderr "functions of `shop` in the native module: 6, not in it: 8."
    And `out/native.rs` has the line "::neoc_module::export!(|| ::neoc_module::Module::new()"

  Scenario: The report says why a native module does not have an item
    Given a package that uses `shop`, `luau-vm` and `neoc-module`
    And the package has a folder `out`
    When I run `module-bindgen --native out shop` in this folder
    Then `out/native.md` has the line "- function `shop::label`: offered as `(&str) -> &str`"
    And `out/native.md` has the line "- struct `shop::Basket`: not available: a native module has no function in it"
    And `out/native.md` has the line "- associated function `shop::Basket::new`: not available: a native module cannot return `Basket`"
    And `out/native.md` has the line "- method `shop::Basket::count`: not available: a native module cannot take `&Basket`"
    And `out/native.md` has the line "- function `shop::halves`: not available: a native module cannot return `(&str, &str)`"
    And `out/native.md` has the line "- function `shop::seconds`: not available: a native module cannot return `Option<u64>`"
    And `out/native.md` has the line "- function `shop::ripen`: not available: a native module cannot run an `async` function"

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
    And `out/native.md` has the line "  - not `(&str) -> (u32, u32)`: a native module cannot return `(u32, u32)`"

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
        impl Measure for &str { type Size = (u32, u32); fn measure(self) -> (u32, u32) { (1, 2) } }
        #[cfg(windows)]
        impl Measure for &str { type Size = Option<u64>; fn measure(self) -> Option<u64> { None } }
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
      And `out/native.md` has the line "| not in it, for a 64-bit integer in an `Option` | 1 |"
      And `out/native.md` has the line "- `shop::measure` `(&str) -> (u32, u32)`: a native module cannot return `(u32, u32)` (only on linux)"
      And `out/native.md` has the line "- `shop::measure` `(&str) -> Option<u64>`: a native module cannot return `Option<u64>` (only on windows)"

    Scenario: A system without its std is an error
      When I run `module-bindgen --native out --target wasm32-unknown-unknown shop` in this folder
      Then it fails with "run `rustup target add wasm32-unknown-unknown`"
      And the folder `out` is empty

    Scenario: A system can only be named once
      When I run `module-bindgen --native out --target x86_64-unknown-linux-gnu --target x86_64-unknown-linux-gnu shop` in this folder
      Then it fails with "two plans are for linux with x86_64"
      And the folder `out` is empty
