Feature: Run scripts without Lute
  As a script author
  I want neoc to bring only Luau
  So that every other library in my project is one that I have chosen

  There is no library in `neoc`. Lute's is a package as any other, and so is Rust's standard library. neoc has neither, and says so if a script
  asks for one. The names `@lute`, `@std`, `@batteries`, `@rust` and `@neoc` belong to the project: they mean what its `.luaurc` or `.config.luau` says.

  Scenario: A plain script needs nothing else
    Given a file `main.luau` containing:
      """
      local fruits = { "plums", "pears" }
      table.sort(fruits)
      print(table.concat(fruits, " "), ...)
      """
    When I run `neoc main.luau 3`
    Then it exits with status 0
    And stderr is empty
    And stdout is "pears plums	main.luau	3"

  Scenario Outline: No library is there, also if everything is allowed
    Given a file `main.luau` containing:
      """
      print("open")
      require("<module>")
      """
    When I run `neoc <flags> main.luau`
    Then it exits with status 1
    And stdout is "open"
    And stderr contains "error requiring module "<module>": <alias> is not a valid alias"
    And stderr does not contain "permission denied"

    Examples:
      | module          | flags       | alias      |
      | @lute/fs        | --no-prompt | @lute      |
      | @lute/fs        | -A          | @lute      |
      | @lute/task      | -A          | @lute      |
      | @std/json       | -A          | @std       |
      | @batteries/toml | -A          | @batteries |
      | @rust/std       | --no-prompt | @rust      |
      | @rust/std       | -A          | @rust      |

  Scenario Outline: Nothing that these libraries were made of is left
    Given a file `main.luau` containing:
      """
      print(pcall(require, "<module>") == false)
      """
    When I run `neoc -A main.luau`
    Then stdout is "true"

    Examples:
      | module        |
      | @rust/lute    |
      | @rust/std/fs  |
      | @neoc/program |
      | @neoc/stdio   |
      | @neoc/luau    |
      | @neoc/task    |
      | @neoc/vm      |

  Scenario Outline: There is no permission for what is not there
    Given a file `main.luau` containing:
      """
      print("open")
      """
    When I run `neoc --allow <module> main.luau`
    Then it exits with status 1
    And stdout is empty
    And stderr contains "there is no module `<module>` to allow"

    Examples:
      | module       |
      | @lute        |
      | @lute/fs     |
      | @rust/std    |
      | @rust/std/fs |

  Scenario: What a project still lists of them is a warning, and allows nothing
    Given a file `neoc.json` containing:
      """
      { "allow": ["@lute/fs", "@rust/std/fs"] }
      """
    And a file `main.luau` containing:
      """
      print("open")
      """
    When I run `neoc main.luau`
    Then it exits with status 0
    And stdout is "open"
    And stderr contains "warning: "
    And stderr contains "there is no module `@lute/fs` to allow"
    And stderr contains "there is no module `@rust/std/fs` to allow"

  Scenario Outline: A project can have its own `@lute`
    Given a file `<file>` containing:
      """
      <configuration>
      """
    And a file `mine/fs.luau` containing:
      """
      return "my own"
      """
    And a file `main.luau` containing:
      """
      print(require("@lute/fs"))
      """
    When I run `neoc main.luau`
    Then it exits with status 0
    And stderr is empty
    And stdout is "my own"

    Examples:
      | file         | configuration                                       |
      | .luaurc      | { "aliases": { "lute": "./mine" } }                 |
      | .config.luau | return { luau = { aliases = { lute = "./mine" } } } |

  Scenario Outline: The other names are free too
    Given a file `.luaurc` containing:
      """
      { "aliases": { "<name>": "./mine" } }
      """
    And a file `mine/toml.luau` containing:
      """
      return "my own"
      """
    And a file `main.luau` containing:
      """
      print(require("@<name>/toml"))
      """
    When I run `neoc main.luau`
    Then stdout is "my own"

    Examples:
      | name      |
      | std       |
      | batteries |
      | rust      |
      | neoc      |

  Scenario: What a project calls `@lute` gets no permission by that name
    Given a file `.luaurc` containing:
      """
      { "aliases": { "lute": "./mine" } }
      """
    And a file `mine/fs.luau` containing:
      """
      return require("./pears/native")
      """
    And the folder `mine/pears` has the native module
    And a file `main.luau` containing:
      """
      print(require("@lute/fs").count())
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "permission denied for module `pears` from mine/pears/native.luau"
    When I run `neoc --allow pears main.luau`
    Then stdout is "3"
