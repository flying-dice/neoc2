Feature: Split a script into files
  As a script author
  I want to load my other Luau files with `require`
  So that I can split a script up, and use a part of it in more than one place

  The rules are Luau's own, but for one: what a script gives to `require` starts with `./`, `../` or `@`, and has no extension. An alias, which starts with
  `@`, is in a `.luaurc` or a `.config.luau`. The path that it stands for can also be `shared/libs`, `~/shared`, or a whole one with an extension.
  Only `@self` needs no such file: it is the folder of an `init.luau`. neoc has no alias of its own, so all others are the project's.
  Unlike in Luau, scripts can leave out the `@` of an alias: `require("pears")` is `require("@pears")`. A name with a `/` still needs it.
  `typeofModule` takes such a name too. A program that embeds the VM chooses whether its scripts can do this.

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
      | .luaurc      | { "aliases": { "shared": "shared" } }                   |
      | .config.luau | return { luau = { aliases = { shared = "./shared" } } } |

  Scenario: A name without `@` is the alias of that name
    Given a file `.luaurc` containing:
      """
      { "aliases": { "pears": "./pears" } }
      """
    And a file `pears.luau` containing:
      """
      return {}
      """
    And a file `main.luau` containing:
      """
      print(require("pears") == require("@pears"))
      """
    When I run `neoc main.luau`
    Then stdout is "true"

  Scenario: A file that has loaded does not run again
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
      price = 5
      print(require("./pears").price)
      print(count)
      """
    And a file `pears.luau` containing:
      """
      count = 3
      return { price = price }
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      nil
      nil
      """

  Scenario Outline: What cannot be loaded says why
    Given a file `main.luau` containing:
      """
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
      | pears    | return 3          | @pears is not a valid alias                 |
      | a/pears  | return 3          | require path must start with a valid prefix |
      | ./pears  | error("no data")  | pears.luau:1: no data                       |
      | ./pears  | local = 1         | pears.luau:1: Expected identifier           |
      | ./pears  | local count = 3   | module ./pears must return a single value    |
      | ./pears  | coroutine.yield() | module can not yield                        |

  Scenario: An error from another file is a text with the lines where that was
    Given a file `main.luau` containing:
      """
      print(select(2, pcall(require, "./pears")))
      print(select(2, pcall(require, "./plums")))
      print("still open")
      """
    And a file `pears.luau` containing:
      """
      error("sold out")
      """
    And a file `plums.luau` containing:
      """

      error({ code = "sold_out" })
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      ./pears.luau:1: sold out[C] function error
      ./pears.luau:1

      unknown error while running module
      [C] function error
      ./plums.luau:2

      still open
      """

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

  Scenario Outline: A folder can have a name like an alias
    Given a file `@rust/main.luau` containing:
      """
      print(require("./std"))
      return "closed"
      """
    And a file `@rust/std.luau` containing:
      """
      return "mine"
      """
    And a file `main.luau` containing:
      """
      require("./@rust/main")
      """
    When I run `neoc <file>`
    Then stdout is "mine"
    And it exits with status 0

    Examples:
      | file            |
      | @rust/main.luau |
      | main.luau       |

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

  Scenario Outline: A name that fits two files is an error
    Given a file `main.luau` containing:
      """
      require("./pears")
      """
    And a file `<one>` containing:
      """
      return 3
      """
    And a file `<other>` containing:
      """
      return 5
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "ambiguous"

    Examples:
      | one             | other           |
      | pears.luau      | pears/init.luau |
      | pears.luau      | pears.lua       |
      | pears/init.luau | pears/init.lua  |
