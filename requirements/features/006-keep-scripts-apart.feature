Feature: Keep scripts apart
  As a Rust developer
  I want to run one script after another in the same VM
  So that each finds everything as it should be, whatever the last one did

  Each script also loads its modules again, so that it does not see what another one changed in them.

  One thing is shared: Luau has one random generator for the whole VM, so `math.randomseed` counts for the next script too.

  Background:
    Given a Rust function `add` that adds two numbers

  Scenario Outline: What a script did is gone for the next
    Given a script that ran `<script>`
    When the same VM runs `assert(own == nil) print(add(2, 3))`
    Then it prints "5"

    Examples:
      | script                                                                              |
      | own = 1                                                                             |
      | setfenv(0, {})                                                                      |
      | error(setmetatable({}, { __tostring = function() setfenv(0, {}) return "no" end })) |

  Scenario Outline: A script cannot change what all scripts share
    When a script runs `<script>`
    Then it fails with "readonly"

    Examples:
      | script                                      |
      | math.abs = nil                              |
      | getmetatable(getfenv()).__index.print = nil |

  Scenario: Source nested too deeply does not end my program
    Given a file `main.luau` with 2000 functions inside each other
    When I run the script
    Then it fails with "main.luau:1:"
