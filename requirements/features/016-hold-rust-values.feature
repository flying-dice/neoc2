Feature: Hold Rust values in a script
  As a Rust developer
  I want to give scripts values of my own types
  So that a script can keep them and pass them back, and Rust's rules for them still hold

  How a script holds a value, and when it is used up, follows the decision "Let use of an object end its loans". Loops over a value are in [Offer a crate to scripts](015-offer-a-crate-to-scripts.feature). What else borrows from an object is still to come.

  A function takes the value as `&T`, `&mut T` or, to have it for itself, as `Object<T>`, and gives one as `Object<T>`. Luau's collector drops a value that no script can reach any more.

  Background:
    Given the Rust type `Basket`, which holds the names of fruits
    And the Rust function `fn basket() -> Object<Basket>`
    And the Rust function `fn put(basket: &mut Basket, fruit: &str)`
    And the Rust function `fn count(basket: &Basket) -> usize`
    And the Rust function `fn first(basket: &Basket) -> &str`, which panics with "it is empty" if it is
    And the Rust function `fn pour(from: &mut Basket, into: &mut Basket)`
    And the Rust function `fn same(one: &Basket, other: &Basket) -> bool`
    And the Rust function `fn sell(basket: Object<Basket>, price: u32) -> usize`

  Scenario: What a function changes in a value stays changed
    When a script runs `local mine = basket() put(mine, "pear") put(mine, "plum") print(count(mine), first(mine))`
    Then it prints a line containing "2"
    And it prints a line containing "pear"

  Scenario: Each value is its own
    When a script runs `local one, other = basket(), basket() put(one, "pear") pour(one, other) print(count(one), count(other))`
    Then it prints a line containing "0	1"

  Scenario: Luau knows its type
    When a script runs `print(type(basket()), typeof(basket()))`
    Then it prints a line containing "userdata	Basket"

  Scenario Outline: Something else in its place is an error
    When a script runs `<script>`
    Then it fails with "<error>"

    Examples:
      | script                | error                                                             |
      | count({})             | invalid argument #1 to 'count' (Basket expected, got table)       |
      | count("pear")         | invalid argument #1 to 'count' (Basket expected, got string)      |
      | count(newproxy())     | invalid argument #1 to 'count' (Basket expected, got userdata)    |
      | count()               | missing argument #1 to 'count' (Basket expected)                  |
      | put(basket(), {})     | invalid argument #2 to 'put' (string expected, got table)         |

  Scenario: One value cannot be changed twice in one call
    When a script runs `local mine = basket() pour(mine, mine)`
    Then it fails with "invalid argument #2 to 'pour' (this call uses the Basket already)"

  Scenario: One value can be read twice in one call
    When a script runs `local mine = basket() print(same(mine, mine))`
    Then it prints "true"

  Scenario: A value that a function has for itself is gone
    When a script runs `local mine = basket() print(sell(mine, 3)) count(mine)`
    Then it prints "0"
    And it fails with "invalid argument #1 to 'count' (the Basket is gone, 'sell' took it)"

  Scenario: A call with a wrong argument takes nothing
    When a script runs `local mine = basket() put(mine, "pear") pcall(sell, mine, "none") print(sell(mine, 3))`
    Then it prints "3"

  Scenario: After a panic, a script can use the value again
    When a script runs `local mine = basket() pcall(first, mine) put(mine, "pear") print(first(mine))`
    Then it prints a line containing "pear"
