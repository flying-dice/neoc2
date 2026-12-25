@module-bindgen
Feature: Offer a crate to scripts
  As a Rust developer
  I want to offer all of a crate to scripts without writing the connection myself
  So that a script can use it with `require`, as it uses Rust's standard library

  The bindings are a file of Rust source, printed from the plan that the report and the types come from. The developer
  puts it into their package, and passes its `MODULE` to `luau-vm`.

  Background:
    Given a Rust crate `shop` containing:
      """
      pub fn label(value: impl ToString) -> String { format!("{} {}", std::any::type_name_of_val(&value), value.to_string()) }
      pub fn is_open() -> bool { true }
      pub unsafe fn peek() {}
      pub mod sales {
          pub fn count() -> u64 { u64::MAX }
          pub fn end(text: &str) -> Result<f64, std::num::ParseFloatError> { text.parse() }
      }
      pub mod staff { pub struct Clerk; }
      pub async fn deliver(text: &str) -> Result<f64, std::num::ParseFloatError> {
          let mut is_there = false;
          std::future::poll_fn(|context| {
              context.waker().wake_by_ref();
              if std::mem::replace(&mut is_there, true) { std::task::Poll::Ready(()) } else { std::task::Poll::Pending }
          }).await;
          text.parse()
      }
      """
    And a package that uses `shop` and `luau-vm`
    And the package has the bindings of `shop`, and offers them to scripts

  Scenario: A script calls its functions
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      print(shop.sales.count())
      print(shop.sales["end"]("2.5"))
      """
    Then it prints:
      """
      18446744073709551615
      2.5
      """

  Scenario: An error of its functions names the line of the script
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      print(shop.sales["end"]("pears"))
      """
    Then it fails with "main.luau:2: invalid float literal"

  Scenario: While an async function waits, the script goes on elsewhere
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      coroutine.wrap(function()
        print("delivered", shop.deliver("2.5"))
        print(pcall(shop.deliver, "pears"))
      end)()
      print("open", shop.is_open())
      """
    Then it prints:
      """
      open	true
      delivered	2.5
      false	invalid float literal
      """

  Scenario: If Rust lets the caller choose a type, the script does so with what it passes
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      print(shop.label(3))
      print(shop.label("3"))
      """
    Then it prints:
      """
      f64 3
      &str 3
      """

  Scenario Outline: A name that scripts do not get says why
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      print(shop.<name>)
      """
    Then it fails with "main.luau:2: <name> is not available: <reason>"

    Examples:
      | name    | reason                        |
      | peek    | it is unsafe                  |
      | staff   | scripts can use nothing in it |

  Scenario: A loop only finds what scripts get, and other names are `nil`
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local names = {}
      for name in shop do table.insert(names, name) end
      table.sort(names)
      print(table.concat(names, " "), shop.pears)
      """
    Then it prints:
      """
      deliver is_open label sales	nil
      """
