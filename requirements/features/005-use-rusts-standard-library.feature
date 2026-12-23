@next
Feature: Use Rust's standard library
  As a script author
  I want Rust's standard library as a Luau module
  So that I get fast, proven building blocks without writing any Rust

  The module is generated from Rust itself, with nothing written by hand, and keeps Rust's names.

  Scenario: Keep items in order
    Given a file `main.luau` containing:
      """
      local std = require("@rust/std")
      local stock = std.collections.BTreeMap.new()
      stock:insert("pears", 3)
      stock:insert("apples", 5)
      for name, count in stock do
        print(`{name} {count}`)
      end
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      apples 5
      pears 3
      """

  Scenario: A failure in Rust is an error that says why
    Given a file `main.luau` containing:
      """
      local std = require("@rust/std")
      print(std.fs.read_to_string("missing.txt"))
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "main.luau:2: No such file or directory"

  Scenario: A map changed by its own loop is an error, not a crash
    Given a file `main.luau` containing:
      """
      local std = require("@rust/std")
      local stock = std.collections.BTreeMap.new()
      stock:insert("pears", 3)
      for name in stock do
        stock:insert(name .. " (old)", 1)
      end
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "main.luau:4:"
    And stderr contains "insert"

  Scenario: A loop that was left does not hold the map
    Given a file `main.luau` containing:
      """
      local std = require("@rust/std")
      local stock = std.collections.BTreeMap.new()
      stock:insert("pears", 3)
      for name in stock do break end
      stock:insert("apples", 5)
      print(stock:len())
      """
    When I run `neoc main.luau`
    Then stdout is "2"

  Scenario Outline: What cannot be in a map says so
    Given a file `main.luau` containing:
      """
      local std = require("@rust/std")
      std.collections.BTreeMap.new():insert(<key>, <value>)
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "<error>"

    Examples:
      | key     | value | error |
      | 0 / 0   | 3     | NaN   |
      | "pears" | {}    | table |

  Scenario: A value that was given away is gone
    Given a file `main.luau` containing:
      """
      local std = require("@rust/std")
      local stock = std.collections.BTreeMap.new()
      std.mem.drop(stock)
      stock:len()
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "main.luau:4:"
    And stderr contains "drop"

  Scenario: What a script cannot use says so
    Given a file `main.luau` containing:
      """
      local std = require("@rust/std")
      std.mem.transmute(1)
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "transmute is not available: it is unsafe"

  Scenario: A mistake is found before the script runs
    Given the Luau types of `@rust/std` are installed in my project
    And a file `main.luau` containing:
      """
      --!strict
      local std = require("@rust/std")
      std.collections.BTreeMap.new():push("pears", 3)
      """
    When I check `main.luau` with Luau's type checker
    Then it reports line 3, because a `BTreeMap` has no `push`
