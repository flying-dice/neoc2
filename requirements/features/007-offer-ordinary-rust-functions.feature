Feature: Offer ordinary Rust functions
  As a Rust developer
  I want to give scripts my functions as they are
  So that I write no code in between, and scripts are told what they got wrong

  How errors and bugs reach a script follows two decisions, "Offer Rust through typed functions" and "Turn a panic into a script error".

  What a panic says also goes to stderr, with its place in the Rust code, as Rust does for every panic. A panic during another panic still ends the program.

  A text of a script is bytes. A function that takes `&str` only gets UTF-8, and one that takes `&[u8]` gets any bytes. Any function can give a `String`, or a `Vec<u8>` for bytes that may be no UTF-8, and a `&str` or `&[u8]` from its arguments.

  A `Vec` of texts is a table: `Vec<&str>` and `Vec<&[u8]>` as arguments, `Vec<String>` and `Vec<Vec<u8>>` as results. Where a function takes an `Option`, a script can pass `nil`, or leave the argument out if all behind it are left out too, and `None` as a result is `nil`. An `Option` holds a single value, and not `()`. A tuple of two to eight single values is several results, as Luau's own functions give them. No argument is a tuple.

  Whole numbers follow two more, "Give 64-bit integers types of their own" and "Calculate with 64-bit integers exactly or not at all". A function that takes or gives one of 128 bits does not compile.

  Background:
    Given the Rust function `fn copies(text: &str, count: u32) -> String`
    And the Rust function `fn load(name: &str) -> Result<String, LoadError>`
    And `load("pears")` fails with the code "not_found" and the message "there are no pears"
    And the Rust function `fn largest() -> u64`, which gives the largest number there is
    And the Rust function `fn smallest() -> i64`, which gives -9223372036854775808
    And the Rust function `fn half(count: u64) -> u64`, which rounds down
    And the Rust function `fn last_position() -> usize`, which gives the largest position there is
    And the Rust function `fn opposite(answer: bool) -> bool`
    And the Rust function `fn reversed(text: &[u8]) -> Vec<u8>`, which gives the bytes from the last to the first
    And the Rust function `fn words(text: &str) -> Vec<String>`
    And the Rust function `fn joined(words: Vec<&str>, separator: Option<&str>) -> String`, which puts a space where it gets no separator
    And the Rust function `fn first_word(text: &str) -> (&str, Option<&str>)`, which gives the text before the first space, and what is behind it if there is one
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

  Scenario Outline: Yes or no is a boolean
    When a script runs `print(opposite(<answer>))`
    Then it prints "<opposite>"

    Examples:
      | answer | opposite |
      | true   | false    |
      | false  | true     |

  Scenario Outline: Only a boolean can say yes or no
    When a script runs `opposite(<argument>)`
    Then it fails with "<error>"

    Examples:
      | argument | error                                                            |
      | 1        | invalid argument #1 to 'opposite' (boolean expected, got number) |
      | nil      | invalid argument #1 to 'opposite' (boolean expected, got nil)    |

  Scenario: A function can take and give bytes that are no UTF-8
    When a script runs `print(reversed("\xff\0a") == "a\0\xff")`
    Then it prints "true"

  Scenario: Several texts are a table, in their order
    When a script runs `print(table.concat(words("pears and plums"), ","))`
    Then it prints "pears,and,plums"

  Scenario: No texts are an empty table
    When a script runs `print(#words(""))`
    Then it prints "0"

  Scenario Outline: A script can pass a table of texts, and leave out what is optional
    When a script runs `print(joined(<arguments>))`
    Then it prints "<result>"

    Examples:
      | arguments                             | result       |
      | { "pears", "plums" }, "-"             | pears-plums  |
      | { "pears", "plums" }                  | pears plums  |
      | { "pears", "plums" }, nil             | pears plums  |
      | { "pears", "plums", colour = "red" }  | pears plums  |

  Scenario Outline: What is wrong in a table is named with its place
    When a script runs `joined(<arguments>)`
    Then it fails with "<error>"

    Examples:
      | arguments          | error                                                               |
      | "pears"            | invalid argument #1 to 'joined' (table expected, got string)        |
      | { "pears", 3 }     | invalid argument #1 to 'joined' (string expected at 2, got number)  |
      | { "pears", "\\xff" } | invalid argument #1 to 'joined' (UTF-8 text expected at 2)          |
      | { "pears" }, {}    | invalid argument #2 to 'joined' (string expected, got table)        |

  Scenario Outline: Several results are several values, and what is not there is nil
    When a script runs `print(first_word("<text>"))`
    Then it prints a line containing "<results>"

    Examples:
      | text            | results         |
      | pears and plums | pears	and plums |
      | pears           | pears	nil       |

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

  Scenario Outline: A large whole number keeps every digit
    When a script runs `<script>`
    Then it prints a line containing "<result>"

    Examples:
      | script                    | result                |
      | print(largest())          | 18446744073709551615  |
      | print(largest() - 1)      | 18446744073709551614  |
      | print(half(largest()))    | 9223372036854775807   |
      | print("up to", largest()) | 18446744073709551615  |
      | print("-" .. largest())   | -18446744073709551615 |

  Scenario: A large whole number is not rounded in silence
    When a script runs `local rounded = largest():tonumber()`
    Then it fails with "18446744073709551615"

  Scenario Outline: A u64 or i64 calculates as a number does, and keeps its type
    When a script runs `<script>`
    Then it prints "<result>"

    Examples:
      | script                      | result              |
      | print(typeof(half(14) + 1)) | u64                 |
      | print(half(14) + -1)        | 6                   |
      | print(20 - half(14))        | 13                  |
      | print(half(14) // 2)        | 3                   |
      | print(half(14) / 7)         | 1                   |
      | print(smallest() // 10)     | -922337203685477581 |
      | print(smallest() % 10)      | 2                   |
      | print(-(smallest() + 1))    | 9223372036854775807 |
      | print(half(4) <= half(6))   | true                |

  Scenario Outline: What a u64 or i64 cannot do is an error
    When a script runs `<script>`
    Then it fails with "<error>"

    Examples:
      | script                              | error                                                                        |
      | print(largest() + 1)                | main.luau:1: cannot calculate 18446744073709551615 + 1: out of range for u64 |
      | print(-half(14))                    | cannot negate 7: out of range for u64                                       |
      | print(half(14) // 0)                | cannot calculate 7 // 0: division by zero                                    |
      | print(half(14) / 2)                 | cannot calculate 7 / 2: not a whole number, // rounds down                   |
      | print(half(14) + 0.5)               | cannot calculate u64 + number: whole number expected                         |
      | print(half(14) + "1")               | cannot calculate u64 + string: whole number expected                         |
      | print(largest() + smallest())       | cannot calculate u64 + i64: one type expected                                |
      | print(half(14) ^ 2)                 | attempt to perform arithmetic (pow) on u64 and number                        |
      | print(half(14) > 5)                 | attempt to compare number < u64                                              |
      | getmetatable(largest()).__add = nil | readonly                                                                     |

  Scenario Outline: A number equals no u64 or i64 until it is made one
    When a script runs `<script>`
    Then it prints "<result>"

    Examples:
      | script                               | result |
      | print(half(14) == 7)                 | false  |
      | print(half(14):tonumber() == 7)      | true   |
      | print(({ [half(14)] = "seven" })[7]) | nil    |

  Scenario Outline: Only a whole number in range can take the place of a u64
    When a script runs `<script>`
    Then it fails with "<error>"

    Examples:
      | script           | error                                                                                |
      | half(-1)         | invalid argument #1 to 'half' (whole number from 0 to 18446744073709551615 expected) |
      | half(0.5)        | invalid argument #1 to 'half' (whole number from 0 to 18446744073709551615 expected) |
      | half("14")       | invalid argument #1 to 'half' (u64 expected, got string)                             |
      | half(smallest()) | invalid argument #1 to 'half' (u64 expected, got i64)                                |

  Scenario: A length or position is a number, and an error when a number cannot hold it
    When a script runs `last_position()`
    Then it fails with "result of 'last_position' is beyond 2^53: 18446744073709551615"

  Scenario: A bug in one function does not take the program down
    When a script runs `print(select(2, pcall(broken))) print("still here")`
    Then it prints a line containing "broken: a bug"
    And it prints a line containing "still here"
