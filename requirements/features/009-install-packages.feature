@next
Feature: Install packages
  As a script author
  I want to install packages into my project, as I would with Node.js
  So that I can use fast modules made by others, without Rust or a compiler

  Background:
    Given a repository with the package `pears`, made from a Rust crate for several systems
    And I installed `pears` in my project

  Scenario: An installed package works at once
    When I run a script that requires `pears`
    Then it can call the functions of the crate
    And my project has the native module for my system only

  Scenario: A mistake is found before the script runs
    When I check a script that calls a function `pears` does not have, with Luau's type checker
    Then it reports the line of the call
