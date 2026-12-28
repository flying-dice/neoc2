Feature: Use Rust's standard library
  As a script author
  I want Rust's standard library as a Luau module
  So that I get fast, proven building blocks without writing any Rust

  The module is generated from Rust itself, and keeps Rust's names. By hand, `neoc` only changes `process.exit`, so that no output is lost, and
  refuses the few functions that would only do harm in a script.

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
    When I run `neoc --allow @rust/std/collections main.luau`
    Then stdout is:
      """
      apples 5
      pears 3
      """

  Scenario: Read a file
    Given a file `pears.txt` containing:
      """
      3 pears
      """
    And a file `main.luau` containing:
      """
      local std = require("@rust/std")
      print(std.fs.read_to_string("pears.txt"))
      """
    When I run `neoc --allow @rust/std/fs main.luau`
    Then it prints a line containing "3 pears"

  Scenario: A failure in Rust is an error that says why
    Given a file `main.luau` containing:
      """
      local std = require("@rust/std")
      local _, problem = pcall(std.fs.read_to_string, "missing.txt")
      print("it says", problem.code)
      std.fs.read_to_string("missing.txt")
      """
    When I run `neoc --allow @rust/std/fs main.luau`
    Then it prints a line containing "not_found"
    And it exits with status 1
    And stderr contains "main.luau:4: "
    And stderr contains "os error 2"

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
    When I run `neoc --allow @rust/std/collections main.luau`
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
    When I run `neoc --allow @rust/std/collections main.luau`
    Then stdout is "2"

  Scenario: Find what is in a map
    Given a file `main.luau` containing:
      """
      local std = require("@rust/std")
      local stock = std.collections.BTreeMap.new()
      stock:insert("pears", 3)
      stock:insert("apples", 5)
      print(stock:get("pears"), stock:get("plums"), stock:len())
      print(stock:pop_first())
      """
    When I run `neoc --allow @rust/std/collections main.luau`
    Then stdout is:
      """
      3	nil	2
      apples	5
      """

  Scenario: A loop that could wait for ever is an error
    Given a file `main.luau` containing:
      """
      local std = require("@rust/std")
      local sender, receiver = std.sync.mpsc.channel()
      for value in receiver do print(value) end
      """
    When I run `neoc --allow @rust/std/sync main.luau`
    Then it exits with status 1
    And stderr contains "main.luau:3:"

  Scenario Outline: What cannot be in a map says so
    Given a file `main.luau` containing:
      """
      local std = require("@rust/std")
      std.collections.BTreeMap.new():insert(<key>, <value>)
      """
    When I run `neoc --allow @rust/std/collections main.luau`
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
    When I run `neoc --allow @rust/std/collections --allow @rust/std/mem main.luau`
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

  Scenario: What only another system has says so
    Given a file `main.luau` containing:
      """
      local std = require("@rust/std")
      for _, name in { "unix", "windows" } do
        local _, message = pcall(function() return std.os[name] end)
        if type(message) == "string" then print(message) end
      end
      """
    When I run `neoc --allow @rust/std/os main.luau`
    Then it prints a line containing " is not available: scripts only get it on "

  Scenario: A script that ends itself loses nothing that it has printed
    Given a file `main.luau` containing:
      """
      print("before")
      require("@rust/std").process.exit(3)
      """
    When I run `neoc --allow @rust/std/process main.luau`
    Then it exits with status 3
    And stdout is "before"

  Scenario Outline: What would only do harm in a script is not available in `neoc`
    Given a file `main.luau` containing:
      """
      require("@rust/std").<module>.<name>()
      """
    When I run `neoc --allow @rust/std main.luau`
    Then it exits with status 1
    And stderr contains "<name> is not available: <reason>"

    Examples:
      | module             | name          | reason                                                             |
      | boxed.Box          | into_non_null | the memory of its value would never be free again                  |
      | mem.ManuallyDrop   | new           | the memory of its value would never be free again                  |
      | mem                | forget        | the memory of its value would never be free again                  |
      | mem.MaybeUninit    | new           | the memory of its value would never be free again                  |
      | process            | abort         | it would lose what the script has printed                          |
      | sync.Barrier       | wait          | nothing could wake the script again                                |
      | sync.Once          | wait          | nothing could wake the script again                                |
      | sync.Once          | wait_force    | nothing could wake the script again                                |
      | sync.OnceLock      | wait          | nothing could wake the script again                                |
      | sync.mpsc.Receiver | recv          | nothing is sent while it waits, use `try_recv`                     |
      | sync.mpsc.Receiver | recv_timeout  | nothing is sent while it waits, use `try_recv`                     |
      | sync.mpsc          | sync_channel  | it aborts the program if there is too little memory, use `channel` |
      | thread             | park          | nothing could wake the script again                                |

  Scenario: What Rust gives a script can have methods
    Given a file `main.luau` containing:
      """
      local std = require("@rust/std")
      local pause = std.time.Duration.from_millis(1500)
      print(pause:as_secs(), pause:subsec_millis())
      """
    When I run `neoc --allow @rust/std/time main.luau`
    Then stdout is:
      """
      1	500
      """

  @next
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
