Feature: Split a script into files
  As a script author
  I want to load my other Luau files with `require`
  So that I can split a script up, and use a part of it in more than one place

  The rules are Luau's own: a path starts with `./`, `../` or `@`, and has no extension. An alias, which starts with `@`, is in a `.luaurc` or a
  `.config.luau`.

  Scenario: Another file
    Given a file `main.luau` containing:
      """
      print(require("./fruit/pears").count)
      """
    And a file `fruit/pears.luau` containing:
      """
      return { count = 3 }
      """
    When I run `neoc main.luau`
    Then stdout is "3"

  Scenario: A folder with a file for itself
    Given a file `main.luau` containing:
      """
      print(require("./fruit"))
      """
    And a file `fruit/init.luau` containing:
      """
      return require("@self/pears") + require("./apples")
      """
    And a file `fruit/pears.luau` containing:
      """
      return 3
      """
    And a file `apples.luau` containing:
      """
      return 5
      """
    When I run `neoc main.luau`
    Then stdout is "8"

  Scenario Outline: An alias
    Given a file `<file>` containing:
      """
      <configuration>
      """
    And a file `shared/pears.luau` containing:
      """
      return 3
      """
    And a file `shop/main.luau` containing:
      """
      print(require("@shared/pears"))
      """
    When I run `neoc shop/main.luau`
    Then stdout is "3"

    Examples:
      | file         | configuration                                           |
      | .luaurc      | { "aliases": { "shared": "./shared" } }                 |
      | .config.luau | return { luau = { aliases = { shared = "./shared" } } } |

  Scenario: A file runs once, however often it is loaded
    Given a file `main.luau` containing:
      """
      print(require("./pears") == require("./fruit/../pears"))
      """
    # Only so that there is a folder `fruit` to pass through.
    And a file `fruit/apples.luau` containing:
      """
      return {}
      """
    And a file `pears.luau` containing:
      """
      print("loaded")
      return {}
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      loaded
      true
      """

  Scenario: A file keeps its globals to itself
    Given a file `main.luau` containing:
      """
      require("./pears")
      print(count)
      """
    And a file `pears.luau` containing:
      """
      count = 3
      return {}
      """
    When I run `neoc main.luau`
    Then stdout is "nil"

  Scenario Outline: What cannot be loaded says why
    Given a file `main.luau` containing:
      """
      print("started")
      require("<path>")
      """
    And a file `pears.luau` containing:
      """
      <pears>
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "<error>"

    Examples:
      | path     | pears             | error                                       |
      | ./apples | return 3          | could not resolve child component "apples"  |
      | @fruit   | return 3          | @fruit is not a valid alias                 |
      | pears    | return 3          | require path must start with a valid prefix |
      | ./pears  | error("no data")  | pears.luau:1: no data                       |
      | ./pears  | local = 1         | pears.luau:1: Expected identifier           |
      | ./pears  | local count = 3   | pears.luau: module must return a single value |
      | ./pears  | coroutine.yield() | pears.luau: module can not yield            |

  Scenario: An error from another file keeps its value
    Given a file `main.luau` containing:
      """
      local _, problem = pcall(require, "./pears")
      print(problem.code)
      """
    And a file `pears.luau` containing:
      """
      error({ code = "sold_out" })
      """
    When I run `neoc main.luau`
    Then stdout is "sold_out"

  Scenario: Files that load each other are an error, not a crash
    Given a file `main.luau` containing:
      """
      require("./pears")
      """
    And a file `pears.luau` containing:
      """
      return require("./apples")
      """
    And a file `apples.luau` containing:
      """
      return require("./pears")
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "stack overflow"

  Scenario Outline: A folder can have any name
    Given a file `@std/main.luau` containing:
      """
      print(require("./json"))
      return "closed"
      """
    And a file `@std/json.luau` containing:
      """
      return "mine"
      """
    And a file `main.luau` containing:
      """
      require("./@std/main")
      """
    When I run `neoc <file>`
    Then stdout is "mine"
    And it exits with status 0

    Examples:
      | file           |
      | @std/main.luau |
      | main.luau      |

  # Windows has no such names. There this only loads a file from a folder in a folder.
  Scenario: A `\` in the name of a folder leads to no other folder
    Given a file `fruit\red/main.luau` containing:
      """
      print(require("./pears"))
      """
    And a file `fruit\red/pears.luau` containing:
      """
      return "mine"
      """
    When I run `neoc fruit\red/main.luau`
    Then stdout is "mine"

  Scenario: A name can have a space
    Given a file `the shop/main.luau` containing:
      """
      print(require("./red pears"))
      """
    And a file `the shop/red pears.luau` containing:
      """
      return "mine"
      """
    When I run `neoc "the shop/main.luau"`
    Then stdout is "mine"

  # On Windows and most Macs both names are one file. On other systems there is no `PEARS`.
  Scenario: A file is one module in upper and lower case
    Given a file `main.luau` containing:
      """
      local found, pears = pcall(require, "./PEARS")
      print(not found or pears == require("./pears"))
      """
    And a file `pears.luau` containing:
      """
      return {}
      """
    When I run `neoc main.luau`
    Then stdout is "true"

  Scenario: A name that fits two files is an error
    Given a file `main.luau` containing:
      """
      require("./pears")
      """
    And a file `pears.luau` containing:
      """
      return 3
      """
    And a file `pears/init.luau` containing:
      """
      return 5
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "ambiguous"
