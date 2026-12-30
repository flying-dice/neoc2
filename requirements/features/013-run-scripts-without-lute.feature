Feature: Run scripts without Lute
  As a script author
  I want neoc to bring only Luau and Rust's standard library
  So that every other library in my project is one that I have chosen

  `@rust/std` is the only library in `neoc`. Lute's is a package as any other. neoc neither has it nor installs it, and says so if a script
  asks for it. The names `@lute`, `@std` and `@batteries` belong to the project: they mean what its `.luaurc` or `.config.luau` says.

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

  Scenario Outline: Lute's library is not there, also if everything is allowed
    Given a file `main.luau` containing:
      """
      print("open")
      require("<module>")
      """
    When I run `neoc <flags> main.luau`
    Then it exits with status 1
    And stdout is "open"
    And stderr contains "main.luau:2: "
    And stderr contains "<alias> is not a valid alias"
    And stderr does not contain "permission denied"

    Examples:
      | module          | flags       | alias      |
      | @lute/fs        | --no-prompt | @lute      |
      | @lute/fs        | -A          | @lute      |
      | @lute/task      | -A          | @lute      |
      | @std/json       | -A          | @std       |
      | @batteries/toml | -A          | @batteries |

  Scenario Outline: Nothing that Lute's library was made of is left
    Given a file `main.luau` containing:
      """
      print(pcall(require, "<module>") == false)
      """
    When I run `neoc -A main.luau`
    Then stdout is "true"

    Examples:
      | module        |
      | @rust/lute    |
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
      | module   |
      | @lute    |
      | @lute/fs |

  Scenario: What a project still lists of Lute is a warning, and allows nothing
    Given a file `neoc.json` containing:
      """
      { "allow": ["@lute/fs"] }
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

  Scenario Outline: The other names of Lute are free too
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

  Scenario: Rust's standard library is there without installing anything
    Given a file `prices.txt` containing:
      """
      pears 3
      """
    And a file `main.luau` containing:
      """
      local std = require("@rust/std")
      local text = std.fs.read_to_string("prices.txt")
      local pause = std.time.Duration.from_millis(1500)
      print(string.match(text, "%a+ %d"), pause:as_secs_f64(), std.primitive.f64.sqrt(16))
      """
    When I run `neoc --allow @rust/std/fs,@rust/std/time main.luau`
    Then it exits with status 0
    And stderr is empty
    And stdout is "pears 3	1.5	4"
