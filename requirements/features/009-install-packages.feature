@next
Feature: Install packages
  As a script author
  I want to install a package into my project with one command, as I would with Node.js
  So that I can use fast modules made by others, without Rust, a compiler or settings to edit

  Background:
    Given the repository `example/pears` has released version 1.2.0 of a package made from a Rust crate
    And its function `count` returns 3
    And a file `main.luau` containing:
      """
      --!strict
      local pears = require("@pears")
      print(pears.count())
      """

  Scenario: An installed package works at once
    When I run `neoc install example/pears`
    And I run `neoc main.luau`
    Then stdout is "3"
    And my project has the native module for my system, and for no other

  Scenario: A mistake is found before the script runs
    Given I ran `neoc install example/pears`
    When I change line 3 to `print(pears.weight())`
    And I check `main.luau` with Luau's type checker
    Then it reports line 3, because `pears` has no `weight`

  Scenario: A project gets the packages it was made with
    Given I ran `neoc install example/pears`
    And `example/pears` has since released version 2.0.0
    When somebody else checks out my project and runs `neoc install`
    Then they have version 1.2.0 of `pears`

  Scenario: Types that do not fit my neoc are pointed out
    Given my project has the Luau types of `@rust/std` for another version of `neoc`
    When I run `neoc install`
    Then stderr names both versions

  Scenario: No module for my system
    Given version 1.2.0 has no native module for my system
    When I run `neoc install example/pears`
    Then it exits with status 1
    And stderr names my system, and the systems that version 1.2.0 has a module for

  Scenario: A failed install changes nothing
    Given the native module that is downloaded does not match its checksum
    When I run `neoc install example/pears`
    Then it exits with status 1
    And my project is as it was
