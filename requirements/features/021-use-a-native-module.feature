Feature: Use a native module
  As a script author
  I want to load the functions of a Rust library as I load any other module
  So that my scripts can do what Luau cannot, and I need neither Rust nor a compiler

  A native module is a file `native.luau` with the Luau types of its functions, and next to it the library for the system: `native.so` on Linux, `native.dylib` on a Mac, `native.dll` on Windows. `neoc install` puts them there. A Rust developer makes the library with the crate `neoc-module`.

  The library and `neoc` are built apart. What both rely on follows the decision "Let native modules only describe themselves", so a new version of `neoc`, Rust or Luau does not break a library.

  A script needs the [permission](017-decide-what-a-script-may-reach.feature) for the module, by its name: that of its folder, which for a package is the
  name of the repository in lower case. The module can do whatever a program can, so allow only one that you trust like a program. A mistake in its unsafe code can end `neoc`.

  A name means one module for the whole run. A second one with the same name from somewhere else is an error, also if everything is allowed.
  All versions of a package in one project have one permission together, but each version loads its own library.
  Behind `--allow` and a space, a name such as `-pears` would be a flag. So it is `--allow=-pears`. `--allow` takes names with English letters, digits,
  `-`, `_` and `.`. A folder with any other name needs `-A`, and neoc does not ask for it at a
  terminal. One that starts with `@` is refused even with `-A`, because those names are neoc's own.

  A call holds up the whole script until it returns, and nothing can stop it meanwhile: no limit, and no end of another VM.

  Background:
    Given the folder `pears` has the native module with these functions:
      """
      fn count() -> i32                                 // returns 3
      fn copies(text: &str, count: u8) -> String
      fn first_word(text: &str) -> &str
      fn second_word(text: &str) -> Option<&str>
      fn sell(count: u32) -> Result<u32, SoldOut>       // of 3 pears
      fn list(options: Data) -> Data                    // the name and size of each pear, from the size `smallest` on
      fn size_of(name: &str) -> Option<f64>
      fn visit() -> u32                                 // how often it was called
      fn broken()                                       // panics with "a bug"
      mod numbers {
          fn largest() -> u64
          fn position(position: usize) -> usize
      }
      """

  Scenario Outline: A script calls its functions as any others
    Given a file `main.luau` containing:
      """
      local pears = require("./pears/native")
      print(<call>)
      """
    When I run `neoc --allow pears main.luau`
    Then stdout is "<result>"

    Examples:
      | call                              | result               |
      | pears.count()                     | 3                    |
      | pears.copies("ab", 3)             | ababab               |
      | pears.first_word("green pears")   | green                |
      | pears.second_word("green pears")  | pears                |
      | pears.second_word("pears")        | nil                  |
      | pears.second_word("pears  ")      | nil                  |
      | pears.second_word("green  pears") | pears                |
      | pears.sell(1)                     | 2                    |
      | pears.numbers.largest()           | 18446744073709551615 |
      | pears.numbers.position(7)         | 7                    |
      | #pears.list()                     | 2                    |
      | pears.list({ smallest = 4 })[1].name | Williams          |
      | pears.size_of("Conference")       | 3                    |
      | pears.size_of("Williams")         | 5                    |
      | pears.size_of("Beth")             | nil                  |
      | select(2, pcall(pears.sell, 4)).code | sold_out          |

  Scenario Outline: A mistake is an error in the script
    Given a file `main.luau` containing:
      """
      local pears = require("./pears/native")
      <call>
      """
    When I run `neoc --allow pears main.luau`
    Then it exits with status 1
    And stderr contains "<error>"

    Examples:
      | call                         | error                                                                              |
      | pears.copies("ab", 256)      | main.luau:2: invalid argument #2 to 'copies' (whole number from 0 to 255 expected) |
      | pears.copies()               | main.luau:2: missing argument #1 to 'copies'                                       |
      | pears.list({ order = print }) | main.luau:2: invalid argument #1 to 'list' (plain data expected, without a value of the type function) |
      | pears.sell(4)                | main.luau:2: there are no pears                                                    |
      | pears.broken()               | main.luau:2: broken: a bug                                                         |
      | pears.count = nil            | attempt to modify a readonly table                                                 |

  Scenario Outline: A library that cannot be used says why
    Given a file `main.luau` containing:
      """
      require("./plums/native")
      """
    And a file `plums/native.luau` containing:
      """
      return nil
      """
    And the library `plums/native` is <library>
    When I run `neoc --allow plums main.luau`
    Then it exits with status 1
    And stderr contains "main.luau:1: could not load the native module './plums/native.luau'"
    And stderr contains "<error>"

    Examples:
      | library              | error                    |
      | for another system   | it is for another system |
      | not made for neoc    | made for another version of neoc, or is no module |

  Scenario: A folder with the name of a library is none
    Given a file `main.luau` containing:
      """
      print(require("./plums/native"))
      """
    And a file `plums/native.luau` containing:
      """
      return "plums"
      """
    And the library `plums/native` is a folder
    When I run `neoc main.luau`
    Then stdout is "plums"

  Scenario: A library that the system cannot open
    Given a file `plums/native.luau` containing:
      """
      return nil
      """
    And the library `plums/native` is damaged
    And a file `main.luau` containing:
      """
      require("./plums/native")
      """
    When I run `neoc --allow plums main.luau`
    Then it exits with status 1
    And stderr says what the system has against it

  Scenario: Several VMs share a library
    Given a file `main.luau` containing:
      """
      local pears = require("./pears/native")
      local others = require("@lute/vm").create("./pears/native")
      pears.visit()
      print(others.visit())
      """
    When I run `neoc --allow pears main.luau`
    Then stdout is "2"

  Rule: A script loads only the native modules that I allow

    Scenario Outline: A refusal names the module and where it is from
      Given the folder `<folder>` has the native module
      And a file `main.luau` containing:
        """
        require("./<folder>/native")
        """
      When I run `neoc <arguments> main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:1: permission denied for module `<name>` from <origin>. "
      And stderr contains "<how to allow it>"

      Examples:
        | folder                                                 | arguments                   | name       | origin                      | how to allow it                       |
        | pears                                                  | --no-native                 | pears      | pears/native.luau           | --allow pears                         |
        | pears                                                  | --allow @lute/fs,@rust/std  | pears      | pears/native.luau           | --allow pears                         |
        | neoc_packages/github.com/example/pears@v1.2.0/pears    | --allow plums               | pears      | neoc_packages/github.com/example/pears@v1.2.0/pears/native.luau | --allow pears                         |
        | my pears                                               | --allow pears               | my pears   | my pears/native.luau        | rename its folder, or allow everything with -A |
        | -pears                                                 | --allow pears               | -pears     | -pears/native.luau          | --allow=-pears                        |

    Scenario: A module is allowed by a name that starts like a flag
      Given the folder `-pears` has the native module
      And a file `main.luau` containing:
        """
        print(require("./-pears/native").count())
        """
      When I run `neoc --allow=-pears main.luau`
      Then stdout is "3"

    Scenario: A native module cannot have a name like those of neoc
      Or else its permission could be taken for one that covers `@lute/fs` too.

      Given the folder `@lute` has the native module
      And a file `main.luau` containing:
        """
        require("./@lute/native")
        """
      When I run `neoc --allow @lute/fs main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:1: could not load the native module './@lute/native.luau': its folder is called `@lute`, and only neoc's own modules have names with an `@` in front"

    Scenario: A folder beside a package is not a version of it
      Given the folder `neoc_packages/github.com/example/pears@v1.2.0/pears` has the native module
      And the folder `neoc_packages/github.com/example/pears` has the native module
      And a file `main.luau` containing:
        """
        require("./neoc_packages/github.com/example/pears@v1.2.0/pears/native")
        require("./neoc_packages/github.com/example/pears/native")
        """
      When I run `neoc --allow pears main.luau`
      Then it exits with status 1
      And stderr contains "there is another native module `pears` already"

    Scenario: Another folder inside a package is not the package
      Given the folder `neoc_packages/github.com/example/pears@v1.2.0/plums` has the native module
      And the folder `neoc_packages/github.com/example/pears@v2.0.0/plums` has the native module
      And a file `main.luau` containing:
        """
        require("./neoc_packages/github.com/example/pears@v1.2.0/plums/native")
        require("./neoc_packages/github.com/example/pears@v2.0.0/plums/native")
        """
      When I run `neoc --allow plums main.luau`
      Then it exits with status 1
      And stderr contains "there is another native module `plums` already"

    Scenario: Each version of a package says where it is from
      Given the folder `neoc_packages/github.com/example/pears@v1.2.0/pears` has the native module
      And the folder `neoc_packages/github.com/example/pears@v2.0.0/pears` has the native module
      And a file `main.luau` containing:
        """
        pcall(require, "./neoc_packages/github.com/example/pears@v1.2.0/pears/native")
        require("./neoc_packages/github.com/example/pears@v2.0.0/pears/native")
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "permission denied for module `pears` from neoc_packages/github.com/example/pears@v2.0.0/pears/native.luau"

    Scenario: What I have not allowed is not even opened
      Given a file `plums/native.luau` containing:
        """
        return nil
        """
      And the library `plums/native` is damaged
      And a file `main.luau` containing:
        """
        require("./plums/native")
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:1: permission denied for module `plums`"

    Scenario Outline: One name does not allow two modules
      Given the folder `other/pears` has the native module
      And a file `main.luau` containing:
        """
        require("./pears/native")
        require("./other/pears/native")
        """
      When I run `neoc <arguments> main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:2: could not load the native module './other/pears/native.luau': there is another native module `pears` already, from pears/native.luau"

      Examples:
        | arguments     |
        | --allow pears |
        | -A            |

    Scenario: The same package in two projects is two modules
      Given the folder `neoc_packages/github.com/example/pears@v1.2.0/pears` has the native module
      And the folder `plums/neoc_packages/github.com/example/pears@v1.2.0/pears` has the native module
      And a file `main.luau` containing:
        """
        require("./neoc_packages/github.com/example/pears@v1.2.0/pears/native")
        require("./plums/neoc_packages/github.com/example/pears@v1.2.0/pears/native")
        """
      When I run `neoc --allow pears main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:2: "
      And stderr contains "there is another native module `pears` already"

    Scenario: Another VM cannot bring in a second module by the same name
      Given the folder `other/pears` has the native module
      And a file `main.luau` containing:
        """
        require("./pears/native")
        require("@lute/vm").create("./other/pears/native")
        """
      When I run `neoc --allow pears main.luau`
      Then it exits with status 1
      And stderr contains "there is another native module `pears` already, from pears/native.luau"

    Scenario: Two versions of a package have one permission
      Given the folder `neoc_packages/github.com/example/pears@v1.2.0/pears` has the native module
      And the folder `neoc_packages/github.com/example/pears@v2.0.0/pears` has the native module
      And a file `main.luau` containing:
        """
        local old = require("./neoc_packages/github.com/example/pears@v1.2.0/pears/native")
        local new = require("./neoc_packages/github.com/example/pears@v2.0.0/pears/native")
        print(old.count() + new.count())
        """
      When I run `neoc --allow pears main.luau`
      Then stdout is "6"
