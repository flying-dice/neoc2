@module-bindgen
Feature: Check scripts against a crate
  As a script author
  I want the Luau types of a Rust crate
  So that my editor and Luau's type checker find my mistakes before the script runs

  The types are a file of Luau, printed from the plan that the report comes from. Until the package manager puts it into
  a project, an alias in `.luaurc` leads to it.

  Rule: The types say what scripts get

    Background:
      Given a Rust crate `shop` containing:
        """
        //! What a shop needs.

        /// Says what something costs.
        ///
        /// The price is in cents:
        ///
        /// ```
        /// assert_eq!(shop::price("pear", 2), 80);
        /// ```
        pub fn price(name: &str, count: u32) -> u32 { count * 10 * name.len() as u32 }

        /// All that was ever sold.
        pub mod sales {
            /// Counts them.
            pub fn count() -> u64 { 3 }
            pub fn undo(_count: u64) -> Result<(), std::fmt::Error> { Ok(()) }
            pub fn end() {}
        }

        pub fn label(value: impl ToString) -> String { value.to_string() }
        pub fn is_open() -> bool { true }
        pub fn initial() -> char { 'p' }

        pub fn swap(bytes: &[u8]) -> Vec<u8> { bytes.iter().rev().copied().collect() }
        pub fn names() -> Vec<String> { Vec::new() }
        pub fn pick(names: Vec<&str>, limit: Option<u64>) -> (String, Option<u32>) {
            (names.concat(), limit.map(|limit| limit as u32))
        }

        #[derive(Debug)]
        pub struct NoPears;
        """
      When I ask for the Luau types of `shop`

    Scenario: They have the documentation of the crate, with its examples as they are
      Then the types have the lines:
        """
        --- Says what something costs.
        ---
        --- The price is in cents:
        ---
        --- ```
        --- assert_eq!(shop::price("pear", 2), 80);
        --- ```
        price: (name: string, count: number) -> number,
        """
      And the types have the lines:
        """
        --- What a shop needs.
        return (nil :: any) :: {
        """

    Scenario: What is inside a module is inside its table
      Then the types have the lines:
        """
        --- All that was ever sold.
        sales: {
            --- Counts them.
            count: () -> u64,
            ["end"]: () -> (),
            --- If it fails, the `code` of the error is `error`.
            undo: (_count: number | u64) -> (),
        },
        """

    Scenario: A function with a choice of types has a signature for each
      Then the types have the line "label: ((value: number) -> string) & ((value: string) -> string),"

    Scenario Outline: Yes or no, bytes, lists of texts, what can be nil and several results have a type too
      Then the types have the line "<line>"

      Examples:
        | line                                                                   |
        | is_open: () -> boolean,                                                |
        | swap: (bytes: string) -> string,                                       |
        | names: () -> {string},                                                 |
        | pick: (names: {string}, limit: (number \| u64)?) -> (string, number?), |

    Scenario: What scripts cannot have is not in the types
      Then the types do not mention "initial"
      And the types do not mention "NoPears"

  Rule: Luau's checker finds mistakes in strict mode

    Background:
      Given a Rust crate `shop` containing:
        """
        pub fn price(name: &str) -> u32 { name.len() as u32 }
        pub fn sold() -> u64 { 3 }
        pub fn owed() -> i64 { -3 }
        pub fn refund(_count: u64) {}
        pub fn label(value: impl ToString) -> String { value.to_string() }
        pub fn is_open() -> bool { true }
        pub fn initial() -> char { 'p' }
        """
      And the Luau types of `shop` are in my project

    Scenario: A correct script is accepted
      Given a file `main.luau` containing:
        """
        --!strict
        local shop = require("@rust/shop")
        local total: number = shop.price("pear") + 1
        local label: string = shop.label(total) .. shop.label("pear")
        local sold = shop.sold()
        local open: boolean = shop.is_open()
        shop.refund(sold)
        shop.refund(2)
        print(label, open, sold + 1, 2 * sold, -shop.owed(), sold < sold, sold:tonumber() + total, `{sold} pears`)
        print(sold .. shop.owed(), (typeof(sold) :: string) == "u64")
        """
      When I check `main.luau` with Luau's type checker
      Then it finds nothing

    Scenario Outline: A mistake is reported with its line
      Given a file `main.luau` containing:
        """
        --!strict
        local shop = require("@rust/shop")
        <mistake>
        """
      When I check `main.luau` with Luau's type checker
      Then it reports line 3, and no other

      Examples: A wrong argument
        | mistake                 |
        | shop.price(5)           |
        | shop.price()            |
        | shop.price("pear", 2)   |
        | shop.label({})          |
        | shop.refund(shop.owed()) |

      Examples: A wrong use of a result
        | mistake                              |
        | print(shop.price("pear"):upper())    |
        | print(shop.sold() == 3)              |
        | print(shop.sold() < 3)               |
        | print(shop.sold() + shop.owed())     |

      Examples: A name that does not exist, or is not available
        | mistake        |
        | shop.weigh()   |
        | shop.initial() |

  Rule: Rust's standard library goes the same way

    Background:
      Given the Luau types of `std` are in my project

    Scenario: A correct script is accepted
      Given a file `main.luau` containing:
        """
        --!strict
        local std = require("@rust/std")
        local text: string = std.fs.read_to_string("notes.txt")
        print(text, std.fs.copy("notes.txt", "copy.txt"):tonumber())
        """
      When I check `main.luau` with Luau's type checker
      Then it finds nothing

    Scenario Outline: A mistake is reported with its line
      Given a file `main.luau` containing:
        """
        --!strict
        local std = require("@rust/std")
        <mistake>
        """
      When I check `main.luau` with Luau's type checker
      Then it reports line 3, and no other

      Examples:
        | mistake                  |
        | std.fs.read_to_string(5) |
        | std.fs.read_to_text("a") |
        | std.mem.transmute(1)     |
