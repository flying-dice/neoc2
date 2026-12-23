Feature: Call Rust from a script
  As a Rust developer
  I want to give scripts my functions by name
  So that they call them like any Luau function

  A function can read 20 arguments. Asking for one beyond that is a bug in the function, and ends the program as a panic does.

  Background:
    Given a Rust function `add` that adds two numbers
    And a Rust function `size` that counts the bytes of a text
    And a Rust function `fail` that raises the error "not today"
    And a Rust function `broken` that panics with "a bug"

  Scenario Outline: A script gets the result
    When a script runs `<script>`
    Then it prints "<result>"

    Examples:
      | script               | result |
      | print(add(2, 3))     | 5      |
      | print(size("héllo")) | 6      |
      | print(size("a\\0b")) | 3      |

  Scenario Outline: A script can catch the error of a Rust function
    When a script runs `<script>`
    Then it prints a line containing "<error>"

    Examples:
      | script                                 | error                       |
      | print(select(2, pcall(fail)))          | not today                   |
      | print(select(2, pcall(add, "two", 3))) | number expected, got string |

  Scenario: An error nobody catches ends the script, not the VM
    Given a script that ran `fail()` and ended with "not today"
    When the same VM runs `print(add(2, 3))`
    Then it prints "5"

  Scenario: A panic ends the program at once, and what was printed is not lost
    When a script runs `print("before") pcall(broken) print("after")`
    Then the program aborts
    And stdout is "before"
    And stderr contains "a bug"
