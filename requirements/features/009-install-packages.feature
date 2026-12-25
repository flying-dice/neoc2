@neoc-install
Feature: Install packages
  As a script author
  I want to install a package into my project with one command, as I would with Node.js
  So that I can use code made by others, without Rust, a compiler or settings to edit

  A package is a public repository on GitHub, and a version of it a tag such as `v1.2.0`. What a project uses is in its
  `neoc.toml`, and exactly what it gets in `neoc.lock`. Both belong in version control. The packages are in
  `neoc_packages`, which does not.

  Rule: One command adds a package

    Background:
      Given `example/pears` has released `v1.2.0` with the files:
        | init.luau | return { count = 3 } |

    Scenario: The latest version
      Given `example/pears` has released `v1.3.0` with the files:
        | init.luau | return { count = 4 } |
      When I run `neoc install example/pears`
      Then stdout is "installed example/pears@v1.3.0"
      And `neoc.toml` is:
        """
        [dependencies]
        pears = "example/pears@v1.3.0"
        """
      And `@pears` is a file with "return { count = 4 }"

    Scenario: It works at once
      Given a file `main.luau` containing:
        """
        print(require("@pears").count)
        """
      When I run `neoc install example/pears`
      And I run `neoc main.luau`
      Then stdout is "3"

    Scenario Outline: A version of my choice
      Given `example/pears` has released `v1.3.0` with the files:
        | init.luau | return { count = 4 } |
      When I run `neoc install <package>`
      Then `@pears` is a file with "return { count = 3 }"

      Examples:
        | package              |
        | example/pears@v1.2.0 |
        | example/pears@1.2.0  |
        | Example/Pears@v1.2.0 |

    Scenario: Another version replaces the one that I had
      Given I ran `neoc install example/pears`
      And `example/pears` has released `v2.0.0` with the files:
        | init.luau | return { count = 5 } |
      When I run `neoc install example/pears`
      Then `@pears` is a file with "return { count = 5 }"
      And my project has the packages:
        | example/pears@v2.0.0 |

    Scenario: My own settings and comments stay
      Given a file `.luaurc` containing:
        """
        {
          // For all of us
          "languageMode": "strict",
          "aliases": { "shop": "./shop" }
        }
        """
      And a file `neoc.toml` containing:
        """
        # What we use
        [dependencies]
        """
      When I run `neoc install example/pears`
      Then `.luaurc` contains "// For all of us"
      And `.luaurc` contains ""shop": "./shop""
      And `neoc.toml` contains "# What we use"

    Scenario: I choose the name
      Given a file `neoc.toml` containing:
        """
        [dependencies]
        fruit = "example/pears@v1.2.0"
        """
      When I run `neoc install`
      Then `@fruit` is a file with "return { count = 3 }"

    Scenario: To remove a package, I delete its line
      Given I ran `neoc install example/pears`
      And a file `neoc.toml` containing:
        """
        """
      When I run `neoc install`
      Then my project has no packages
      And `.luaurc` does not contain "pears"

    Scenario: A line that I deleted by mistake comes back with the package
      Given I ran `neoc install example/pears`
      And a file `neoc.toml` containing:
        """
        """
      When I run `neoc install example/pears`
      Then `neoc.toml` contains "example/pears@v1.2.0"

    Scenario: Without packages, no `.luaurc` is made
      Given I ran `neoc install example/pears`
      And I deleted `.luaurc`
      And a file `neoc.toml` containing:
        """
        """
      When I run `neoc install`
      Then my project has no packages
      And there is no `.luaurc`

    Scenario: The names of packages that are gone go away too
      Given I ran `neoc install example/pears`
      And I deleted `neoc.toml`
      And I deleted `neoc.lock`
      And I deleted `neoc_packages`
      When I run `neoc install`
      Then `.luaurc` does not contain "pears"

  Rule: Everyone gets the same

    Background:
      Given `example/pears` has released `v1.2.0` with the files:
        | init.luau | return { count = 3 } |
      And I ran `neoc install example/pears`

    Scenario: A project keeps the versions that it was made with
      Given `example/pears` has released `v1.3.0` with the files:
        | init.luau | return { count = 4 } |
      When somebody else checks out my project and runs `neoc install`
      Then `@pears` is a file with "return { count = 3 }"

    Scenario: A release that was changed later is refused
      Given `example/pears` has replaced `v1.2.0` by the files:
        | init.luau | return os.exit |
      When somebody else checks out my project and runs `neoc install`
      Then it exits with status 1
      And stderr contains "Somebody changed the release after it was published"
      And my project has no packages

    Scenario: A package that somebody else has locked again is installed again
      Given `example/pears` has replaced `v1.2.0` by the files:
        | init.luau | return { count = 9 } |
      And somebody else has locked my project again
      When I run `neoc install`
      Then `@pears` is a file with "return { count = 9 }"

    Scenario: What is installed needs no network
      Given GitHub cannot be reached
      When I run `neoc install`
      Then stdout is "everything is installed"

    Scenario: A build server never changes what we agreed on
      Given a file `neoc.toml` containing:
        """
        [dependencies]
        pears = "example/pears@v1.3.0"
        """
      When I run `neoc install --locked`
      Then it exits with status 1
      And stderr contains "neoc.lock does not fit neoc.toml"
      And my project is as it was

  Rule: Packages can use packages

    Scenario: A package finds what it uses, and I do not see it
      Given `example/plums` has released `v1.0.0` with the files:
        | init.luau | return 5 |
      And `example/pears` has released `v1.2.0` with the files:
        | init.luau | return require("@plums")                                |
        | neoc.toml | dependencies.plums = "example/plums@v1.0.0" |
      And a file `main.luau` containing:
        """
        print(require("@pears"))
        print(pcall(require, "@plums"))
        """
      When I run `neoc install example/pears`
      And I run `neoc main.luau`
      Then it prints a line containing "5"
      And it prints a line containing "false"

    Scenario: Compatible versions become one, the newest that anyone names
      Given `example/plums` has released `v1.0.0`, `v1.1.0` and `v1.2.0`
      And `example/pears` has released `v1.0.0` with the files:
        | neoc.toml | dependencies.plums = "example/plums@v1.1.0" |
      And a file `neoc.toml` containing:
        """
        [dependencies]
        pears = "example/pears@v1.0.0"
        plums = "example/plums@v1.0.0"
        """
      When I run `neoc install`
      Then my project has the packages:
        | example/pears@v1.0.0 |
        | example/plums@v1.1.0 |

    Scenario: Versions that are not compatible are there side by side
      Given `example/plums` has released `v1.0.0` with the files:
        | init.luau | return "old" |
      And `example/plums` has released `v2.0.0` with the files:
        | init.luau | return "new" |
      And `example/pears` has released `v1.0.0` with the files:
        | neoc.toml | dependencies.plums = "example/plums@v1.0.0" |
      And I ran `neoc install example/pears`
      When I run `neoc install example/plums`
      Then `@plums` is a file with "return "new""
      And in `example/pears@v1.0.0`, `@plums` is a file with "return "old""

    Scenario: One name can stand for different packages
      Given `example/plums` has released `v1.0.0` with the files:
        | init.luau | return "example" |
      And `other/plums` has released `v1.0.0` with the files:
        | init.luau | return "other" |
      And `example/pears` has released `v1.0.0` with the files:
        | neoc.toml | dependencies.plums = "other/plums@v1.0.0" |
      And I ran `neoc install example/pears`
      When I run `neoc install example/plums`
      Then `@plums` is a file with "return "example""
      And in `example/pears@v1.0.0`, `@plums` is a file with "return "other""

    Scenario: What the author of a package has installed does not get in the way
      Given `example/plums` has released `v1.0.0` with the files:
        | init.luau | return 5 |
      And `example/pears` has released `v1.0.0` with the files:
        | neoc.toml | dependencies.plums = "example/plums@v1.0.0"                                     |
        | .luaurc   | { "aliases": { "plums": "./neoc_packages/github.com/example/plums@v1.0.0/plums", "src": "./src" } } |
      When I run `neoc install example/pears`
      Then the `.luaurc` of `example/pears@v1.0.0` does not contain "plums"
      And the `.luaurc` of `example/pears@v1.0.0` contains ""src": "./src""

    Scenario: A name that a package forgot to explain is pointed out
      Given `example/pears` has released `v1.0.0` with the files:
        | init.luau | return require("@plums") + require("@std/json") + require("@self/b")                                  |
        | b.luau    | return require("@src/a")                                                                            |
        | .luaurc   | { "aliases": { "plums": "./neoc_packages/github.com/example/plums@v1.0.0/plums", "src": "./src" } } |
      When I run `neoc install example/pears`
      Then it prints a line containing "warning: it loads `@plums`, which its neoc.toml does not name"

    Scenario: The names of a `.config.luau` are not known, so nothing is said about them
      Given `example/pears` has released `v1.0.0` with the files:
        | a.luau       | return require("@src/b")                     |
        | .config.luau | return { luau = { aliases = { src = "./src" } } } |
      When I run `neoc install example/pears`
      Then stdout is "installed example/pears@v1.0.0"

    Scenario: An `init.luau` does not see the names in the `.luaurc` next to it
      Given `example/pears` has released `v1.0.0` with the files:
        | init.luau | return require("@src/a")              |
        | .luaurc   | { "aliases": { "src": "./src" } } |
      When I run `neoc install example/pears`
      Then it prints a line containing "warning: it loads `@src`"

  Rule: Native modules are installed for my system

    The Luau types of the native module are the file `native.luau`. The module comes with the release, once for each system.

    Background:
      Given `example/pears` has released `v1.2.0` with the files:
        | init.luau   | return require("@self/native")               |
        | native.luau | return (nil :: any) :: { count: () -> number } |
        | neoc.toml   | native.systems = ["<my system>", "z80-sharp-mz700"] |

    Scenario: I get the native module for my system, and for no other
      Given the release `v1.2.0` of `example/pears` has native modules for all its systems
      When I run `neoc install example/pears`
      Then stdout is "installed example/pears@v1.2.0, with native code"
      And `@pears` has the native module for my system next to it, and no other
      And `neoc.lock` contains "z80-sharp-mz700"

    @next
    Scenario: A native module works at once
      Given the release `v1.2.0` of `example/pears` has native modules for all its systems
      And its function `count` returns 3
      And a file `main.luau` containing:
        """
        print(require("@pears").count())
        """
      When I run `neoc install example/pears`
      And I run `neoc main.luau`
      Then stdout is "3"

    @next
    Scenario: A mistake is found before the script runs
      Given I ran `neoc install example/pears`
      And a file `main.luau` containing:
        """
        --!strict
        local pears = require("@pears")
        print(pears.weight())
        """
      When I check `main.luau` with Luau's type checker
      Then it reports line 3, because `pears` has no `weight`

    Scenario: A lock file that has lost a native module is refused
      Given the release `v1.2.0` of `example/pears` has native modules for all its systems
      And I ran `neoc install example/pears`
      And I deleted `neoc_packages`
      And `neoc.lock` has lost everything from "[package.native]" on
      When I run `neoc install --locked`
      Then it exits with status 1
      And stderr contains "neoc.lock does not have what `example/pears@v1.2.0` needs"

    Scenario: No module for my system
      Given `example/pears` has released `v1.2.1` with the files:
        | native.luau | return nil                          |
        | neoc.toml   | native.systems = ["z80-sharp-mz700"] |
      And the release `v1.2.1` of `example/pears` has native modules for all its systems
      When I run `neoc install example/pears`
      Then it exits with status 1
      And stderr contains "has no native module for <my system>, only for z80-sharp-mz700"
      And my project is as it was

    Scenario: A native module that is not what it should be
      Given the release `v1.2.0` of `example/pears` has native modules that do not match their checksums
      When I run `neoc install example/pears`
      Then it exits with status 1
      And stderr contains "is not what it should be"
      And my project is as it was

  Rule: A failed install changes nothing

    Background:
      Given `example/plums` has released `v1.0.0` with the files:
        | init.luau | return 5 |
      And I ran `neoc install example/plums`

    Scenario Outline: What cannot be installed says why
      Given `example/pears` has released `v1.0.0` with the files:
        | <file> | <content> |
      When I run `neoc install <package>`
      Then it exits with status 1
      And stderr contains "<error>"
      And my project is as it was

      Examples:
        | package              | file      | content                                     | error                                        |
        | example/apples       | init.luau | return 1                                    | no public repository `example/apples`        |
        | example/pears@v3.0.0 | init.luau | return 1                                    | no public `example/pears@v3.0.0`             |
        | example/pears        | neoc.toml | dependencies.figs = "example/figs@v1.0.0"   | no public `example/figs@v1.0.0`              |
        | example/pears        | neoc.toml | dependencies = 1                            | example/pears@v1.0.0/neoc.toml: `dependencies` is not a table |
        | example/pears        | ../x.luau | return 1                                    | not every system can have                    |
        | example/pears        | aux.luau  | return 1                                    | not every system can have                    |
        | pears                | init.luau | return 1                                    | `pears` is not a repository on GitHub        |

    Scenario: A folder cannot be made
      Given `other/figs` has released `v1.0.0` with the files:
        | init.luau | return 1 |
      And `example/pears` has released `v1.0.0` with the files:
        | neoc.toml | dependencies.figs = "other/figs@v1.0.0" |
      And a file `neoc_packages/github.com/other` in the way
      When I run `neoc install example/pears`
      Then it exits with status 1
      And my project is as it was

    Scenario: My own alias has the name already
      Given `example/pears` has released `v1.0.0` with the files:
        | init.luau | return 1 |
      And a file `.luaurc` containing:
        """
        { "aliases": { "pears": "./mine" } }
        """
      When I run `neoc install example/pears`
      Then it exits with status 1
      And stderr contains "already has an alias `pears` for something else"
      And my project is as it was

    Scenario: Settings in a `.config.luau`
      Given `example/pears` has released `v1.0.0` with the files:
        | init.luau | return 1 |
      And a file `.config.luau` containing:
        """
        return {}
        """
      When I run `neoc install example/pears`
      Then it exits with status 1
      And stderr contains ".config.luau"
      And my project is as it was

  Rule: Two installs at once do not mix

    Scenario: Two packages are added at the same time
      Given `example/pears` has released `v1.0.0`, `v1.1.0` and `v1.2.0`
      And `example/plums` has released `v1.0.0`, `v1.1.0` and `v1.2.0`
      When I run `neoc install example/pears` and `neoc install example/plums` at the same time
      And I run the one again that says "the project was changed in the meantime"
      Then my project has the packages:
        | example/pears@v1.2.0 |
        | example/plums@v1.2.0 |
      And `neoc.toml` contains "example/pears@v1.2.0"
      And `neoc.toml` contains "example/plums@v1.2.0"

  Rule: The types of `@rust/std` fit neoc

    @next
    Scenario: Types that do not fit my neoc are pointed out
      Given my project has the Luau types of `@rust/std` for another version of `neoc`
      When I run `neoc install`
      Then stderr names both versions
