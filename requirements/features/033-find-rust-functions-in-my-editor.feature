@neoc-install @linux
Feature: Find Rust functions in my editor
  As a script author
  I want my editor to show what a native package offers
  So that I find a function, call it rightly and see a mistake before the script runs

  An editor gets this from a language server for Luau. These scenarios ask a real one, `luau-lsp`, as an editor does. It
  needs no more than the names that `neoc install` writes into `.luaurc`. [The guide](http://pages.beluga-sirius.net/neoc2-docs-9678d1/use-an-editor.html) has the
  setup. In a script below, `|` is the cursor, and not part of the script.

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
        | orchard.gather("fig")          | gather   |
