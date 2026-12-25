Feature: Use a native module
  As a script author
  I want to load the functions and types of a Rust library as I load any other module
  So that my scripts can do what Luau cannot, and I need neither Rust nor a compiler

  A native module is a file `native.luau` with the Luau types of its functions, and next to it the library for the system: `native.so` on Linux, `native.dylib` on a Mac, `native.dll` on Windows. `neoc install` puts them there. A Rust developer makes the library with the crate `neoc-module`.

  The library and `neoc` are built apart. What both rely on follows the decision "Let native modules only describe themselves", so a new version of `neoc`, Rust or Luau does not break a library.

  A native module can do whatever a program can, so a script needs the permission `all` to load one. A mistake in its unsafe code can end `neoc`.

  Background:
    Given the folder `pears` has the native module with these functions:
      """
      fn count() -> i32                                 // returns 3
      fn copies(text: &str, count: u8) -> String
      fn first_word(text: &str) -> &str
      fn second_word(text: &str) -> Option<&str>
      fn sell(count: u32) -> Result<u32, SoldOut>       // of 3 pears
      fn list(options: Data) -> Data                    // the name and size of each pear, from the size `smallest` on
      fn size_of(name: &str) -> Option<f64>
      fn broken()                                       // panics with "a bug"
      mod numbers {
          fn largest() -> u64
          fn position(position: usize) -> usize
      }
      struct Basket;                                    // holds the names of fruits, and is an object for scripts
      fn basket() -> Object<Basket>
      impl Basket {
          fn put(basket: &mut Basket, fruit: &str)
          fn count(basket: &Basket) -> usize
          fn pour(from: &mut Basket, to: &mut Basket)
          fn empty(basket: Object<Basket>) -> Vec<String>
      }
      """

  Scenario Outline: A script calls its functions as any others
    Given a file `main.luau` containing:
      """
      local pears = require("./pears/native")
      print(<call>)
      """
    When I run `neoc --allow=all main.luau`
    Then stdout is "<result>"

    Examples:
      | call                              | result               |
      | pears.count()                     | 3                    |
      | pears.copies("ab", 3)             | ababab               |
      | pears.first_word("green pears")   | green                |
      | pears.second_word("green pears")  | pears                |
      | pears.second_word("pears")        | nil                  |
      | pears.sell(1)                     | 2                    |
      | pears.numbers.largest()           | 18446744073709551615 |
      | pears.numbers.position(7)         | 7                    |
      | #pears.list()                     | 2                    |
      | pears.list({ smallest = 4 })[1].name | Williams          |
      | pears.size_of("Conference")       | 3                    |
      | pears.size_of("Beth")             | nil                  |
      | select(2, pcall(pears.sell, 4)).code | sold_out          |

  Scenario: A script holds an object of the module, and calls its methods
    Given a file `main.luau` containing:
      """
      local pears = require("./pears/native")
      local basket = pears.basket()
      basket:put("pear")
      basket:put("plum")
      print(`{typeof(basket)} {basket:count()}: {table.concat(basket:empty(), ", ")}`)
      """
    When I run `neoc --allow=all main.luau`
    Then stdout is "Basket 2: pear, plum"

  Scenario Outline: A mistake with an object is an error in the script
    Given a file `main.luau` containing:
      """
      local pears = require("./pears/native")
      local basket, used = pears.basket(), pears.basket()
      used:empty()
      <call>
      """
    When I run `neoc --allow=all main.luau`
    Then it exits with status 1
    And stderr contains "<error>"

    Examples:
      | call                 | error                                                                              |
      | basket.count("pear") | main.luau:4: invalid argument #1 to 'count' (Basket expected, got string)          |
      | basket:pour(basket)  | main.luau:4: invalid argument #2 to 'pour' (this call uses the Basket already)     |
      | used:count()         | main.luau:4: invalid argument #1 to 'count' (the Basket is gone, 'empty' took it)  |

  Scenario Outline: A mistake is an error in the script
    Given a file `main.luau` containing:
      """
      local pears = require("./pears/native")
      <call>
      """
    When I run `neoc --allow=all main.luau`
    Then it exits with status 1
    And stderr contains "<error>"

    Examples:
      | call                         | error                                                                              |
      | pears.copies("ab", 256)      | main.luau:2: invalid argument #2 to 'copies' (whole number from 0 to 255 expected) |
      | pears.copies()               | main.luau:2: missing argument #1 to 'copies'                                       |
      | pears.list({ order = print }) | main.luau:2: invalid argument #1 to 'list' (plain data expected, without a value of the type function) |
      | pears.sell(4)                | main.luau:2: there are no pears                                                    |
      | pears.broken()               | main.luau:2: broken: a bug                                                         |
      | pears.count = nil            | attempt to modify a readonly table                                                 |

  Scenario Outline: A library that cannot be used says why
    Given a file `main.luau` containing:
      """
      require("./plums/native")
      """
    And a file `plums/native.luau` containing:
      """
      return nil
      """
    And the library `plums/native` is <library>
    When I run `neoc --allow=all main.luau`
    Then it exits with status 1
    And stderr contains "main.luau:1: could not load the native module of 'plums/native.luau'"
    And stderr contains "<error>"

    Examples:
      | library              | error                    |
      | for another system   | it is for another system |
      | not made for neoc    | made for another version of neoc, or is no module |

  Scenario: A folder with the name of a library is none
    Given a file `main.luau` containing:
      """
      print(require("./plums/native"))
      """
    And a file `plums/native.luau` containing:
      """
      return "plums"
      """
    And the library `plums/native` is a folder
    When I run `neoc main.luau`
    Then stdout is "plums"

  Scenario: A library that the system cannot open
    Given a file `plums/native.luau` containing:
      """
      return nil
      """
    And the library `plums/native` is damaged
    And a file `main.luau` containing:
      """
      require("./plums/native")
      """
    When I run `neoc --allow=all main.luau`
    Then it exits with status 1
    And stderr says what the system has against it

  Scenario Outline: Without the permission for everything, no library is loaded
    Given a file `main.luau` containing:
      """
      require("./pears/native")
      """
    When I run `neoc <arguments> main.luau`
    Then it exits with status 1
    And stderr contains "main.luau:1: could not load the native module of 'pears/native.luau': it needs a permission"
    And stderr contains "--allow=all"

    Examples:
      | arguments                                          |
      | --no-native                                        |
      | --allow=read,write,network,environment,programs |
