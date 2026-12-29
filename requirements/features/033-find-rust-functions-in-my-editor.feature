@neoc-install @linux
Feature: Find Rust functions in my editor
  As a script author
  I want my editor to show what `@rust/std` and a native package offer
  So that I find a function, call it rightly and see a mistake before the script runs

  An editor gets this from a language server for Luau. These scenarios ask a real one, `luau-lsp`, as an editor does. It
  needs no more than the names that `neoc install` writes into `.luaurc`. [The guide](../../docs/use-an-editor.md) has the
  setup. In a script below, `|` is the cursor, and not part of the script.

  Rule: The editor knows `@rust/std`

    Background:
      Given the Luau types of `@rust/std` are installed in my project

    Scenario: It completes a module, and the methods of a value
      When I ask my editor what can follow in:
        """
        local std = require("@rust/std")
        std.fs.|
        """
      Then it offers "read_to_string"
      When I ask my editor what can follow in:
        """
        local std = require("@rust/std")
        local pause = std.time.Duration.from_secs(3)
        pause:|
        """
      Then it offers "as_secs"

    Scenario: It explains a function in the words of Rust's documentation
      When I point my editor at the cursor in:
        """
        local std = require("@rust/std")
        std.fs.read_to|_string("pears.txt")
        """
      Then it shows "(path: string)"
      And it shows "Reads the entire contents of a file into a string."

    Scenario: It names the parameters while I write a call
      When I ask my editor for the parameters at the cursor in:
        """
        local std = require("@rust/std")
        std.fs.write(|)
        """
      Then it shows "path: string, contents: string"

    Scenario: What a value lends is checked, and runs
      A script gets a copy of a number or a text that Rust only lends, and can loop over a container.

      Given a file `main.luau` containing:
        """
        --!strict
        local std = require("@rust/std")
        local stock: std.collections_BTreeMap<string, number> = std.collections.BTreeMap.new()
        stock:insert("pears", 3)
        local count = stock:get("pears")
        if count then
          print(count + 1)
        end
        for name, number in stock do
          print(name:upper(), number * 2)
        end
        """
      When my editor checks `main.luau`
      Then it finds no mistake
      When I run `neoc -A main.luau`
      Then stdout is "4\nPEARS\t6"

  Rule: The editor reports a mistake at its line

    Background:
      Given the Luau types of `@rust/std` are installed in my project

    Scenario Outline: A wrong name, argument or result
      Given a file `main.luau` containing:
        """
        --!strict
        local std = require("@rust/std")
        <mistake>
        """
      When my editor checks `main.luau`
      Then it reports a mistake only in line 3, with "<message>"

      Examples:
        | mistake                                                    | message         |
        | std.fs.read_to_strin("pears.txt")                          | read_to_strin   |
        | std.fs.read_to_string(3)                                   | 'string'        |
        | print(std.time.Duration.from_secs(3):upper())              | 'upper'         |
        | local _: number = std.fs.read_to_string("pears.txt")       | 'number'        |

    Scenario: The larger of two numbers comes from Luau, because `std.cmp.max` compares texts
      `neoc` runs this without an error, and compares "10" and "9" as texts. The editor finds it.

      Given a file `main.luau` containing:
        """
        --!strict
        local std = require("@rust/std")
        print(std.cmp.max(10, 9))
        """
      When my editor checks `main.luau`
      Then it reports a mistake only in line 3, with "Expected this to be 'string', but got 'number'"
      Given a file `main.luau` containing:
        """
        --!strict
        local std = require("@rust/std")
        print(math.max(10, 9), std.cmp.max("pear", "fig"))
        """
      When my editor checks `main.luau`
      Then it finds no mistake
      When I run `neoc -A main.luau`
      Then stdout is "10\tpear"

    Scenario Outline: What scripts cannot have is a mistake too, and `neoc` says why
      The editor only sees that the name is not there. The reason comes when the script runs, and is in the report of the bindings.

      Given a file `main.luau` containing:
        """
        --!strict
        local std = require("@rust/std")
        <call>
        """
      When my editor checks `main.luau`
      Then it reports a mistake only in line 3, with "<name>"
      When I run `neoc -A main.luau`
      Then it exits with status 1
      And stderr contains "<reason>"

      Examples: A borrowed result, and a reference to change
        | call                                                   | name    | reason                              |
        | std.collections.HashMap.new():keys()                   | keys    | keys is not available: it gives     |
        | std.mem.replace(1, 2)                                  | replace | replace is not available: it takes  |

  Rule: The editor knows a native package

    Background:
      Given `example/orchard` has released `v1.0.0` with the native module that `module-bindgen` has made of a crate
      And I ran `neoc install example/orchard`

    Scenario: It completes functions and the methods of an object
      When I ask my editor what can follow in:
        """
        local orchard = require("@orchard")
        orchard.|
        """
      Then it offers "greeting"
      And it offers "Basket"
      When I ask my editor what can follow in:
        """
        local orchard = require("@orchard")
        local basket = orchard.Basket.new()
        basket:|
        """
      Then it offers "add_all"
      And it does not offer "new"

    Scenario: It explains a method, and names its parameters
      When I point my editor at the cursor in:
        """
        local orchard = require("@orchard")
        local basket = orchard.Basket.new()
        basket:add|_all(orchard.Basket.new())
        """
      Then it shows "other: Basket"
      And it shows "Puts in what the other basket has."
      When I ask my editor for the parameters at the cursor in:
        """
        local orchard = require("@orchard")
        local basket = orchard.Basket.new()
        basket:add_all(|)
        """
      Then it shows "other: Basket"

    Scenario: A script that it accepts runs
      Given a file `main.luau` containing:
        """
        --!strict
        local orchard = require("@orchard")
        local basket = orchard.Basket.new()
        basket:put("pear")
        basket:add_all(orchard.packed("plum"))
        print(orchard.greeting("Ann"), basket:count(), basket:top())
        """
      When my editor checks `main.luau`
      Then it finds no mistake
      When I run `neoc --allow orchard main.luau`
      Then stdout is "Hello, Ann!\t2\tplum"

    Scenario Outline: It reports a mistake at its line
      Given a file `main.luau` containing:
        """
        --!strict
        local orchard = require("@orchard")
        <mistake>
        """
      When my editor checks `main.luau`
      Then it reports a mistake only in line 3, with "<message>"

      Examples: A wrong use
        | mistake                                          | message  |
        | orchard.greeting(1)                              | 'string' |
        | orchard.Basket.new():add_all(orchard.stamp())    | Basket   |

      Examples: What a native module cannot carry, for which `native.md` has the reason
        | mistake                        | message  |
        | orchard.halves("pears")        | halves   |

  Rule: A project for Lute stays as it is

    Background:
      Given my home folder has the types that `lute setup` writes
      And a file `.luaurc` as `lute setup --with-luaurc` writes it
      And a file `main.luau` containing:
        """
        --!strict
        local fs = require("@lute/fs")
        local path = require("@std/path")
        print(fs.exists("pears.txt"), path.basename("shop/pears.txt"))
        """

    Scenario: The editor needs nothing of neoc for it
      When my editor checks `main.luau`
      Then it finds no mistake
      When I run `neoc -A main.luau`
      Then stdout is "false\tpears.txt"
      When I ask my editor what can follow in:
        """
        local fs = require("@lute/fs")
        fs.|
        """
      Then it offers "exists"

    Scenario: The types of `@rust/std` come beside those of Lute
      Given `example/rust-types` has released the Luau types of `@rust/std` for my `neoc`
      And I ran `neoc install example/rust-types`
      When my editor checks `main.luau`
      Then it finds no mistake
      When I ask my editor what can follow in:
        """
        local fs, std = require("@lute/fs"), require("@rust/std")
        std.fs.|
        """
      Then it offers "read_to_string"
