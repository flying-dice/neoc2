Feature: Offer ordinary Rust functions
  As a Rust developer
  I want to give scripts my functions as they are
  So that I write no code in between, and scripts are told what they got wrong

  How errors and bugs reach a script follows two decisions, "Offer Rust through typed functions" and "Turn a panic into a script error".

  What a panic says also goes to stderr, with its place in the Rust code, as Rust does for every panic. A panic during another panic still ends the program.

  Until large whole numbers can keep every digit, a function that takes or gives one of 64 bits does not compile.

  Background:
    Given the Rust function `fn copies(text: &str, count: u32) -> String`
    And the Rust function `fn load(name: &str) -> Result<String, LoadError>`
    And `load("pears")` fails with the code "not_found" and the message "there are no pears"
    And the Rust function `fn largest() -> u64`, which gives the largest number there is
    And the Rust function `fn broken()`, which panics with "a bug"

  Scenario: Arguments and results follow from the function
    When a script runs `print(copies("ab", 3))`
    Then it prints "ababab"

  Scenario Outline: A wrong argument is named
    When a script runs `<script>`
    Then it fails with "<error>"

    Examples:
      | script             | error                                                        |
      | copies("ab", {})   | invalid argument #2 to 'copies' (number expected, got table) |
      | copies("ab", -1)   | invalid argument #2 to 'copies'                              |
      | copies("ab", 0.5)  | invalid argument #2 to 'copies'                              |
      | copies("ab")       | missing argument #2 to 'copies'                              |
      | copies("\\xff", 1) | invalid argument #1 to 'copies' (UTF-8 text expected)        |

  Scenario: A script can tell what failed
    When a script runs `local ok, err = pcall(load, "pears") print(ok, err.code, err)`
    Then it prints a line containing "not_found"
    And it prints a line containing "there are no pears"

  Scenario: An error nobody catches says where it happened
    When a script runs `load("pears")`
    Then it fails with "main.luau:1: there are no pears"

  Scenario: The message of an error can be shown without the place
    When a script runs `local function try() load("pears") end print(select(2, pcall(try)).message)`
    Then it prints "there are no pears"

  @next
  Scenario Outline: A large whole number keeps every digit
    When a script runs `<script>`
    Then it prints a line containing "<result>"

    Examples:
      | script               | result               |
      | print(largest())     | 18446744073709551615 |
      | print(largest() - 1) | 18446744073709551614 |

  @next
  Scenario: A large whole number is not rounded in silence
    When a script runs `local rounded = largest():tonumber()`
    Then it fails with "18446744073709551615"

  Scenario: A bug in one function does not take the program down
    When a script runs `print(select(2, pcall(broken))) print("still here")`
    Then it prints a line containing "broken: a bug"
    And it prints a line containing "still here"
