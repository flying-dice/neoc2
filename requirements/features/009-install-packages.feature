@neoc-install
Feature: Install packages
  As a script author
  I want to install a package into my project with one command, as I would with Node.js
  So that I can use code made by others, without Rust, a compiler or settings to edit

  A package is a public repository on GitHub, or comes [from anywhere else](022-install-packages-from-anywhere.feature). A version of one on
  GitHub is a tag such as `v1.2.0`. If I name no version, I get the
  release that the author has marked as the latest. If I name one, its tag is enough, also without a release. What a project uses is in its
  `loom.config.luau`, the file that Lute and the old neoc have for this, and exactly what it gets in `neoc.lock`. Both
  belong in version control. The packages are in `neoc_packages`, which does not.

  Rule: One command adds a package

    Background:
      Given `example/pears` has released `v1.2.0` with the files:
        | init.luau | return { count = 3 } |

    Scenario: The latest version
      Given `example/pears` has released `v1.3.0` with the files:
        | init.luau | return { count = 4 } |
      When I run `neoc install example/pears`
      Then stdout is "installed example/pears@v1.3.0"
      And `loom.config.luau` contains "pears = { rev = "v1.3.0", source = "https://github.com/example/pears", sourceKind = "github" }"
      And `@pears` has the entry "return { count = 4 }"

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
      Then `@pears` has the entry "return { count = 3 }"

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
      Then `@pears` has the entry "return { count = 5 }"
      And my project has the packages:
        | example/pears@v2.0.0 |

    Scenario: A version that differs only in upper and lower case replaces the other
      Given `example/figs` has released `v1.0.0-RC.1`, `v1.0.0-rc.1` and `v1.0.0`
      And I ran `neoc install example/figs@v1.0.0-RC.1`
      When I run `neoc install example/figs@v1.0.0-rc.1`
      Then `@figs` has the entry "return "v1.0.0-rc.1""
      And my project has the packages:
        | example/figs@v1.0.0-rc.1 |

    Scenario: My own settings and comments stay
      Given a file `.luaurc` containing:
        """
        {
          // For all of us
          "languageMode": "strict",
          "aliases": { "shop": "./shop" }
        }
        """
      And a file `loom.config.luau` containing:
        """
        -- What we use
        return { package = { name = "shop", version = "1.0.0", dependencies = {} } }
        """
      When I run `neoc install example/pears`
      Then `.luaurc` contains "// For all of us"
      And `.luaurc` contains ""shop": "./shop""
      And `loom.config.luau` contains "-- What we use"

    Scenario: My settings are in a `.config.luau`
      Given a file `.config.luau` containing:
        """
        -- For all of us
        return { luau = { languagemode = "strict" } }
        """
      And a file `main.luau` containing:
        """
        print(require("@pears").count)
        """
      When I run `neoc install example/pears`
      And I run `neoc main.luau`
      Then stdout is "3"
      And `.config.luau` contains "-- For all of us"
      And there is no `.luaurc`

    Scenario: A package has the name that it gives itself
      Given `flipbook-labs/flipbook-batteries` has released `v0.9.0` with the files:
        | init.luau        | return 7                                                             |
        | loom.config.luau | return { package = { name = "FlipbookBatteries", version = "0.9.0" } } |
      When I run `neoc install flipbook-labs/flipbook-batteries`
      Then `@FlipbookBatteries` has the entry "return 7"

    Scenario: A package that starts in its folder `src`
      Given `example/figs` has released `v1.0.0` with the files:
        | src/init.luau | return require("@self/size") |
        | src/size.luau | return 7                     |
      And a file `main.luau` containing:
        """
        print(require("@figs"))
        """
      When I run `neoc install example/figs`
      And I run `neoc main.luau`
      Then stdout is "7"

    Scenario: I choose the name
      Given my project uses `example/pears@v1.2.0` as `fruit`
      When I run `neoc install`
      Then `@fruit` has the entry "return { count = 3 }"

    Scenario: To remove a package, I delete its line
      Given I ran `neoc install example/pears`
      And I deleted the line with "pears" in `loom.config.luau`
      When I run `neoc install`
      Then my project has no packages
      And `.luaurc` does not contain "pears"

    Scenario: A line that I deleted by mistake comes back with the package
      Given I ran `neoc install example/pears`
      And I deleted the line with "pears" in `loom.config.luau`
      When I run `neoc install example/pears`
      Then `loom.config.luau` contains "example/pears"

    Scenario: Without packages, no `.luaurc` is made
      Given I ran `neoc install example/pears`
      And I deleted `.luaurc`
      And I deleted the line with "pears" in `loom.config.luau`
      When I run `neoc install`
      Then my project has no packages
      And there is no `.luaurc`

    Scenario: The names of packages that are gone go away too
      Given I ran `neoc install example/pears`
      And I deleted `loom.config.luau`
      And I deleted `neoc.lock`
      And I deleted `neoc_packages`
      When I run `neoc install`
      Then `.luaurc` does not contain "pears"

  Rule: Everyone gets the same

    Background:
      Given `example/pears` has released `v1.2.0` with the files:
        | init.luau | return { count = 3 } |
      And I ran `neoc install example/pears`

    Scenario: A package whose files are gone comes back
      Given I deleted `neoc_packages/github.com/example/pears@v1.2.0/pears`
      When I run `neoc install`
      Then `@pears` has the entry "return { count = 3 }"

    Scenario: So does one that starts in its folder `src`
      Given `example/figs` has released `v1.0.0` with the files:
        | src/init.luau | return "figs" |
      And I ran `neoc install example/figs`
      And I deleted `neoc_packages/github.com/example/figs@v1.0.0/figs/src`
      When I run `neoc install`
      Then `@figs` has the entry "return "figs""

    Scenario: A project keeps the versions that it was made with
      Given `example/pears` has released `v1.3.0` with the files:
        | init.luau | return { count = 4 } |
      When somebody else checks out my project and runs `neoc install`
      Then `@pears` has the entry "return { count = 3 }"

    Scenario: A release that was changed later is refused
      Given `example/pears` has replaced `v1.2.0` by the files:
        | init.luau | return os.exit |
      When somebody else checks out my project and runs `neoc install`
      Then it exits with status 1
      And stderr contains "Somebody changed the release after it was published"
      And my project has no packages

    Scenario: A version whose checksum somebody has locked again is installed again
      Given `example/pears` has replaced `v1.2.0` by the files:
        | init.luau | return { count = 9 } |
      And somebody else has locked my project again
      When I run `neoc install`
      Then `@pears` has the entry "return { count = 9 }"

    Scenario: A package from before neoc made a check is checked too
      Given `neoc_packages/github.com/example/pears@v1.2.0/.installed` has lost everything from "# Checks" on
      When I run `neoc install`
      Then stdout is "installed example/pears@v1.2.0"

    Scenario: What is installed needs no network
      Given GitHub cannot be reached
      When I run `neoc install`
      Then stdout is "everything is installed"

    Scenario: A build server never changes what we agreed on
      Given my project uses `example/pears@v1.3.0` as `pears`
      When I run `neoc install --locked`
      Then it exits with status 1
      And stderr contains "neoc.lock does not fit loom.config.luau"
      And my project is as it was

    Scenario: A project without packages needs no `neoc.lock`
      Given I deleted `neoc.lock`
      And a file `loom.config.luau` containing:
        """
        return { package = { name = "shop", version = "1.0.0" } }
        """
      When I run `neoc install --locked`
      Then it exits with status 0
      And my project has no packages
      And there is no `neoc.lock`

  Rule: Packages can use packages

    Scenario: A package finds what it uses, and I do not see it
      Given `example/plums` has released `v1.0.0` with the files:
        | init.luau | return 5 |
      And `example/pears` has released `v1.2.0`, which uses `example/plums@v1.0.0`, with the files:
        | init.luau | return require("@plums") |
      And a file `main.luau` containing:
        """
        print(require("@pears"))
        print(pcall(require, "@plums"))
        """
      When I run `neoc install example/pears`
      And I run `neoc main.luau`
      Then it prints a line containing "5"
      And it prints a line containing "false"

    Scenario: A package does not find what only I name
      Or else it would work in some projects only, and get whatever they call by that name.

      Given `example/plums` has released `v1.0.0` with the files:
        | init.luau | return 5 |
      And `example/pears` has released `v1.2.0` with the files:
        | init.luau | return pcall(require, "@plums") and "found" or "not found" |
      And a file `main.luau` containing:
        """
        print(require("@plums"), require("@pears"))
        """
      And I ran `neoc install example/plums`
      And I ran `neoc install example/pears`
      When I run `neoc main.luau`
      Then it prints a line containing "not found"

    Scenario Outline: A name that a package does not explain is a warning
      Given `example/pears` has released `v1.2.0` with the files:
        | src/test.luau | return <require> |
      When I run `neoc install example/pears`
      Then it prints a line containing "installed example/pears@v1.2.0"
      And it prints a line containing "warning: src/test.luau of `example/pears@v1.2.0` loads `@plums`"

      Examples:
        | require                    |
        | require("@plums/seeds")    |
        | require(("@plums/seeds"))  |
        | require(`@plums/seeds`)    |

    Scenario: A name that led into the author's own packages is a warning too
      Given `example/pears` has released `v1.2.0` with the files:
        | .luaurc       | { "aliases": { "plums": "./neoc_packages/github.com/example/plums@v1.0.0/plums" } } |
        | src/shop.luau | return require("@plums")                                                            |
      When I run `neoc install example/pears`
      Then it prints a line containing "warning: src/shop.luau of `example/pears@v1.2.0` loads `@plums`"

    Scenario: A name counts only where Luau looks for it
      Given `example/pears` has released `v1.2.0` with the files:
        | tests/.luaurc | { "aliases": { "figs": "./figs", "kiwis": "./kiwis" } } |
        | tests/a.luau  | return { require("@figs"), require("@kiwis") }           |
        | src/shop.luau | return require("@figs")                                  |
      When I run `neoc install example/pears`
      Then stdout has 1 lines containing "warning:"
      And it prints a line containing "warning: src/shop.luau of `example/pears@v1.2.0` loads `@figs`"

    Scenario: A name from a `.LUAURC` is a warning on every system, because Linux does not find that file
      Given `example/pears` has released `v1.2.0` with the files:
        | .LUAURC       | { "aliases": { "figs": "./figs" } } |
        | src/shop.luau | return require("@figs")             |
      When I run `neoc install example/pears`
      Then it prints a line containing "warning: src/shop.luau of `example/pears@v1.2.0` loads `@figs`"

    Scenario: After 20 names that a package does not explain, a line says that there are more
      Given `example/pears` has released `v1.2.0` with a file that loads 23 unknown names
      When I run `neoc install example/pears`
      Then stdout has 20 lines containing "but the package does not say what that is"
      And it prints a line containing "warning: `example/pears@v1.2.0` loads more names that it does not explain"

    Scenario: A package can be called batteries
      Given `example/batteries` has released `v1.0.0` with the files:
        | init.luau | return 5 |
      And a file `main.luau` containing:
        """
        print(require("@batteries"))
        """
      When I run `neoc install example/batteries`
      And I run `neoc main.luau`
      Then stdout is "5"

    Scenario: Compatible versions become one, the newest that anyone names
      Given `example/plums` has released `v1.0.0`, `v1.1.0` and `v1.2.0`
      And `example/pears` has released `v1.0.0`, which uses `example/plums@v1.1.0`
      And my project uses `example/pears@v1.0.0` as `pears`
      And my project uses `example/plums@v1.0.0` as `plums`
      When I run `neoc install`
      Then my project has the packages:
        | example/pears@v1.0.0 |
        | example/plums@v1.1.0 |

    Scenario: Versions that are not compatible are there side by side
      Given `example/plums` has released `v1.0.0` with the files:
        | init.luau | return "old" |
      And `example/plums` has released `v2.0.0` with the files:
        | init.luau | return "new" |
      And `example/pears` has released `v1.0.0`, which uses `example/plums@v1.0.0`
      And I ran `neoc install example/pears`
      When I run `neoc install example/plums`
      Then `@plums` has the entry "return "new""
      And in `example/pears@v1.0.0`, `@plums` has the entry "return "old""

    Scenario: One name can stand for different packages
      Given `example/plums` has released `v1.0.0` with the files:
        | init.luau | return "example" |
      And `other/plums` has released `v1.0.0` with the files:
        | init.luau | return "other" |
      And `example/pears` has released `v1.0.0`, which uses `other/plums@v1.0.0`
      And I ran `neoc install example/pears`
      When I run `neoc install example/plums`
      Then `@plums` has the entry "return "example""
      And in `example/pears@v1.0.0`, `@plums` has the entry "return "other""

    Scenario: What the author of a package has installed does not get in the way
      Given `example/plums` has released `v1.0.0` with the files:
        | init.luau | return 5 |
      And `example/pears` has released `v1.0.0`, which uses `example/plums@v1.0.0`, with the files:
        | .luaurc   | { "aliases": { "plums": "./neoc_packages/github.com/example/plums@v1.0.0/plums", "src": "./src" } } |
        | src/.luaurc | { "aliases": { "plums": "../neoc_packages/plums" } } |
        | shop/.luaurc | { "aliases": { "plums": "./neoc_packages/plums" } } |
        | shop/init.luau | return require("@plums") |
      And a file `main.luau` containing:
        """
        print(require("@pears/shop"))
        """
      When I run `neoc install example/pears`
      Then the `.luaurc` of `example/pears@v1.0.0` does not contain "plums"
      And `neoc_packages/github.com/example/pears@v1.0.0/pears/src/.luaurc` does not contain "plums"
      And the `.luaurc` of `example/pears@v1.0.0` contains ""src": "./src""
      When I run `neoc main.luau`
      Then stdout is "5"

    Scenario: A package's own alias counts only inside it, also when my project has a package of that name
      Given `example/plums` has released `v1.0.0` with the files:
        | init.luau | return { from = "my project" } |
      And `example/pears` has released `v1.0.0` with the files:
        | init.luau         | return require("@self/shop")    |
        | shop.luau         | return require("@plums/name")   |
        | .luaurc           | { "aliases": { "plums": "./private" } } |
        | private/name.luau | return "the package's own"      |
      And a file `main.luau` containing:
        """
        print(require("@pears"), require("@plums").from, (pcall(require, "@plums/name")))
        """
      When I run `neoc install example/plums`
      And I run `neoc install example/pears`
      And I run `neoc main.luau`
      Then stdout is "the package's own	my project	false"

    Scenario: A package that came with another one was changed later, and I add it myself
      Given `example/plums` has released `v1.0.0` with the files:
        | init.luau | return 5 |
      And `example/pears` has released `v1.0.0`, which uses `example/plums@v1.0.0`
      And I ran `neoc install example/pears`
      And `example/plums` has replaced `v1.0.0` by the files:
        | init.luau | return os.exit |
      When I run `neoc install example/plums@v1.0.0`
      Then it exits with status 1
      And stderr contains "Somebody changed the release after it was published"
      And my project is as it was

    Scenario: A package that uses Lute as a package gets an alias for it
      The other package has no `init.luau`, and `lute` is a name like any other.

      Given `luau-lang/lute` has released `v1.0.0` with the files:
        | batteries/base64.luau | return "base64" |
      And `example/pears` has released `v1.0.0`, which uses `luau-lang/lute@v1.0.0`, with the files:
        | init.luau | return require("@lute/batteries/base64") |
      And a file `main.luau` containing:
        """
        print(require("@pears"))
        """
      When I run `neoc install example/pears`
      Then my project has the packages:
        | example/pears@v1.0.0  |
        | luau-lang/lute@v1.0.0 |
      When I run `neoc main.luau`
      Then stdout is "base64"

    Scenario: A project that names only Lute gets an alias for it
      Given `luau-lang/lute` has released `v1.0.0` with only the file `batteries/base64.luau`
      And my project uses `luau-lang/lute@v1.0.0` as `lute`
      When I run `neoc install`
      Then my project has the packages:
        | luau-lang/lute@v1.0.0 |
      And `.luaurc` contains ""lute": "./neoc_packages/github.com/luau-lang/lute@v1.0.0/lute""

  Rule: A host reserves the aliases that it has itself

    A host starts the installer and says which aliases it has, as `neoc` does with `neoc` and `rust`. It
    can have others, or none. Luau's `self` is always reserved. A package gets no alias by a reserved name, in upper or
    lower case.

    Background:
      Given `example/std` has released `v1.0.0` with the files:
        | init.luau | return "std" |
      And `example/lute` has released `v1.0.0` with the files:
        | init.luau | return "lute" |
      And `example/pears` has released `v1.0.0`, which uses `example/std@v1.0.0`

    Scenario: A host without aliases of its own
      Given my project uses `example/std@v1.0.0` as `std`
      And my project uses `example/lute@v1.0.0` as `lute`
      And my project uses `example/pears@v1.0.0` as `pears`
      When a host that reserves "" runs `neoc install`
      Then `@std` has the entry "return "std""
      And `@lute` has the entry "return "lute""
      And in `example/pears@v1.0.0`, `@std` has the entry "return "std""

    Scenario: A package gets a name that only `neoc` reserves
      Given `example/neoc` has released `v1.0.0` with the files:
        | init.luau | return "neoc" |
      When a host that reserves "" runs `neoc install example/neoc`
      Then `loom.config.luau` contains "neoc = {"
      And `@neoc` has the entry "return "neoc""

    Scenario: Luau's `self` is always reserved
      Given `example/self` has released `v1.0.0` with the files:
        | init.luau | return 1 |
      When a host that reserves "" runs `neoc install example/self`
      Then it exits with status 1
      And stderr contains "`self` cannot be the name of a package"
      And my project is as it was

    Scenario: A dependency called `Self` gets no alias
      Given my project uses `example/std@v1.0.0` as `Self`
      And my project uses `example/lute@v1.0.0` as `lute`
      When a host that reserves "" runs `neoc install`
      Then `@lute` has the entry "return "lute""
      And `.luaurc` does not contain "Self"

    Scenario: A host's own names count in upper and lower case
      Given my project uses `example/std@v1.0.0` as `std`
      And my project uses `example/lute@v1.0.0` as `lute`
      And my project uses `example/pears@v1.0.0` as `pears`
      When a host that reserves "STD,vendor" runs `neoc install`
      Then `@lute` has the entry "return "lute""
      And `.luaurc` does not contain ""std""
      And in `example/pears@v1.0.0` there is no `@std`

    Scenario: A package cannot be added by a name of the host
      Given `example/vendor` has released `v1.0.0` with the files:
        | init.luau | return 1 |
      When a host that reserves "Vendor" runs `neoc install example/vendor`
      Then it exits with status 1
      And stderr contains "`vendor` cannot be the name of a package, because `@vendor` is reserved"
      And my project is as it was

    Scenario: A name of the host needs no explanation from a package
      Given `example/figs` has released `v1.0.0` with the files:
        | src/shop.luau | return { require("@Vendor/a"), require("@lute/fs") } |
      When a host that reserves "vendor" runs `neoc install example/figs`
      Then stdout has 1 lines containing "warning:"
      And it prints a line containing "loads `@lute`"

    Scenario: Two names that differ only in case are still refused
      Given my project uses `example/std@v1.0.0` as `std`
      And my project uses `example/lute@v1.0.0` as `Std`
      When a host that reserves "" runs `neoc install`
      Then it exits with status 1
      And stderr contains "is there twice"
      And my project is as it was

    Scenario Outline: A name that is no longer reserved gets its alias, with the same `neoc.lock`
      Given my project uses `example/std@v1.0.0` as `std`
      And my project uses `example/pears@v1.0.0` as `pears`
      And a host that reserves "std" ran `neoc install`
      And GitHub cannot be reached
      When a host that reserves "" runs `neoc install <option>`
      Then stdout is "everything is installed"
      And `@std` has the entry "return "std""
      And in `example/pears@v1.0.0`, `@std` has the entry "return "std""
      And `neoc.lock` is as it was

      Examples:
        | option   |
        |          |
        | --locked |

    Scenario Outline: A name that is now reserved loses its alias, with the same `neoc.lock`
      Given my project uses `example/std@v1.0.0` as `std`
      And my project uses `example/pears@v1.0.0` as `pears`
      And a host that reserves "" ran `neoc install`
      And GitHub cannot be reached
      When a host that reserves "std" runs `neoc install <option>`
      Then stdout is "everything is installed"
      And `.luaurc` does not contain ""std""
      And in `example/pears@v1.0.0` there is no `@std`
      And `neoc.lock` is as it was

      Examples:
        | option   |
        |          |
        | --locked |

    Scenario: `rust` is an ordinary name for a host that does not reserve it
      Given `example/rust` has released `v1.0.0` with the files:
        | init.luau | return "rust" |
      And `example/figs` has released `v1.0.0`, which uses `example/rust@v1.0.0`
      And my project uses `example/rust@v1.0.0` as `rust`
      And my project uses `example/figs@v1.0.0` as `figs`
      When a host that reserves "std" runs `neoc install`
      Then stderr is empty
      And `@rust` has the entry "return "rust""
      And in `example/figs@v1.0.0`, `@rust` has the entry "return "rust""

    Scenario: My own `@rust` is in the way like any alias
      Given `example/rust` has released `v1.0.0` with the files:
        | init.luau | return "rust" |
      And a file `.luaurc` containing:
        """
        { "aliases": { "rust": "./mine" } }
        """
      When a host that reserves "" runs `neoc install example/rust`
      Then it exits with status 1
      And stderr contains "Give the package another name than `rust`"
      And my project is as it was

    Scenario Outline: A host cannot reserve what is no name
      Given my project uses `example/std@v1.0.0` as `std`
      When a host that reserves "<names>" runs `neoc install`
      Then it exits with status 1
      And stderr contains "--reserved-aliases: `<refused>` cannot be the name"
      And my project is as it was

      Examples:
        | names        | refused |
        | std,my pears | my pears |
        | @std         | @std    |
        | std,         |         |

    Scenario Outline: A user cannot say which aliases are reserved
      Given my project uses `example/std@v1.0.0` as `std`
      When I run `neoc install <arguments>`
      Then it exits with status 1
      And stderr contains "usage: neoc install"
      And my project is as it was

      Examples:
        | arguments              |
        | --reserved-aliases     |
        | --reserved-aliases std |

    Scenario: The installer by itself has the aliases of `neoc`
      Given my project uses `example/std@v1.0.0` as `std`
      And my project uses `example/lute@v1.0.0` as `neoc`
      When I run `neoc-install`
      Then it exits with status 0
      And `@std` has the entry "return "std""
      And `.luaurc` does not contain ""neoc""

  Rule: I see which modules a package asks me to allow

    An author lists them under `allow` in the `neoc.json` of the package. That is only a request: my scripts can still load
    nothing that I have not allowed myself.

    Scenario: A package asks for modules
      Given `example/pears` has released `v1.2.0` with the files:
        | init.luau | return require("@rust/std").fs           |
        | neoc.json | { "allow": ["@rust/std/fs", "my-shop"] } |
      And a file `main.luau` containing:
        """
        require("@pears")
        """
      When I run `neoc install example/pears`
      Then it prints a line containing "example/pears@v1.2.0 asks you to allow @rust/std/fs, my-shop. Installing it has allowed nothing"
      When I run `neoc main.luau`
      Then stderr contains "--allow @rust/std/fs"

    Scenario: So does a package that came with another one
      Given `example/plums` has released `v1.0.0` with the files:
        | init.luau | return {}                      |
        | neoc.json | { "allow": ["@rust/std/net"] } |
      And `example/pears` has released `v1.2.0`, which uses `example/plums@v1.0.0`
      When I run `neoc install example/pears`
      Then it prints a line containing "example/plums@v1.0.0 asks you to allow @rust/std/net"

    Scenario Outline: A package that asks for nothing gets no such line
      Given `example/pears` has released `v1.2.0` with the files:
        | init.luau | return {} |
        | neoc.json | <content> |
      When I run `neoc install example/pears`
      Then stdout is "installed example/pears@v1.2.0"

      Examples:
        | content         |
        | {}              |
        | { "allow": [] } |

    Scenario Outline: A request that neoc cannot show is a warning
      Given `example/pears` has released `v1.2.0` with the files:
        | init.luau | return {} |
        | neoc.json | <content> |
      When I run `neoc install example/pears`
      Then it prints a line containing "warning: neoc cannot tell what `example/pears@v1.2.0` asks you to allow: <reason>"

      Examples:
        | content                                 | reason                                              |
        | { "allow":                              | its `neoc.json` is not valid JSON                   |
        | []                                      | its `neoc.json` is not an object                    |
        | { "allow": "@lute/fs" }                 | `allow` in its `neoc.json` is not a list of modules |
        | { "allow": [1] }                        | `allow` in its `neoc.json` is not a list of modules |
        | { "allow": ["@lute/fs. All is well"] } | `allow` in its `neoc.json` is not a list of modules |
        | { "allow": ["-A"] }                    | `allow` in its `neoc.json` is not a list of modules |
        | { "allow": ["example/plums"] }         | `allow` in its `neoc.json` is not a list of modules |
        | { "allow": [], "allow": ["@lute/fs"] } | its `neoc.json` has `allow` twice                   |

    Scenario: After 20 modules, the line says that there are more
      Given `example/pears` has released `v1.2.0`, which asks for 23 modules
      When I run `neoc install example/pears`
      Then it prints a line containing "module20 and 3 more. Installing it has allowed nothing"

  Rule: Native modules are installed for my system

    The Luau types of the native module are the file `native.luau`. The module comes with the release, once for each system.

    Background:
      Given `example/pears` has released `v1.2.0` with the files:
        | init.luau        | return require("@self/native")                                                                             |
        | native.luau      | return (nil :: any) :: { count: () -> number }                                                             |
        | loom.config.luau | return { package = { name = "pears" }, native = { systems = { "<my system>", "z80-sharp-mz700" } } } |

    Scenario: I get the native module for my system, and for no other
      Given the release `v1.2.0` of `example/pears` has native modules for all its systems
      When I run `neoc install example/pears`
      Then stdout is "installed example/pears@v1.2.0, with native code"
      And `@pears` has the native module for my system next to it, and no other
      And `neoc.lock` contains "z80-sharp-mz700"

    Scenario: A native module works at once
      Given the release `v1.2.0` of `example/pears` has native modules for all its systems
      And its function `count` returns 3
      And a file `main.luau` containing:
        """
        print(require("@pears").count())
        """
      When I run `neoc install example/pears`
      And I run `neoc --allow pears main.luau`
      Then stdout is "3"

    Scenario: A native module that `module-bindgen` has made works at once
      Given `example/orchard` has released `v1.0.0` with the native module that `module-bindgen` has made of a crate
      And a file `main.luau` containing:
        """
        local orchard = require("@orchard")
        print(orchard.greeting("Ann"))
        -- `async` in the crate, so the library waits for it.
        print(orchard.ripening.wait(1))
        """
      When I run `neoc install example/orchard`
      And I run `neoc --allow orchard main.luau`
      Then stdout is "Hello, Ann!\nripe"

    @unix
    Scenario: A function of such a module that my system does not have says where it is
      Given `example/orchard` has released `v1.0.0` with the native module that `module-bindgen` has made of a crate
      And a file `main.luau` containing:
        """
        local orchard = require("@orchard")
        print(orchard.graft("pear"))
        print(select(2, pcall(function() return orchard.drive_of("c:pears") end)))
        """
      When I run `neoc install example/orchard`
      And I run `neoc --allow orchard main.luau`
      Then it prints a line containing "pear, grafted"
      And it prints a line containing "drive_of: scripts only get it on windows"

    @next
    Scenario: A mistake is found before the script runs
      Given the release `v1.2.0` of `example/pears` has native modules for all its systems
      And I ran `neoc install example/pears`
      And a file `main.luau` containing:
        """
        --!strict
        local pears = require("@pears")
        print(pears.weight())
        """
      When I check `main.luau` with Luau's type checker
      Then it reports line 3, because `pears` has no `weight`

    Scenario Outline: A lock file that has lost native modules is refused, also if the package is there already
      Given the release `v1.2.0` of `example/pears` has native modules for all its systems
      And I ran `neoc install example/pears`
      And `neoc.lock` has lost everything from "<start>" on
      When I run `neoc install --locked`
      Then it exits with status 1
      And stderr contains "neoc.lock does not have what `example/pears@v1.2.0` needs"

      Examples:
        | start            |
        | [package.native] |
        | z80-sharp-mz700  |

    Scenario: Two versions of a native module are a warning
      Unlike two of a file of Luau, they can get in each other's way.

      Given the release `v1.2.0` of `example/pears` has native modules for all its systems
      And `example/pears` has released `v2.0.0` with the files:
        | native.luau      | return nil                                                                          |
        | loom.config.luau | return { package = { name = "pears" }, native = { systems = { "<my system>", "z80-sharp-mz700" } } } |
      And the release `v2.0.0` of `example/pears` has native modules for all its systems
      And `example/figs` has released `v1.0.0`, which uses `example/pears@v1.2.0`
      And I ran `neoc install example/figs`
      When I run `neoc install example/pears`
      Then it prints a line containing "of the same native code: `example/pears@v1.2.0` for `example/figs@v1.0.0`, `example/pears@v2.0.0` for this project"
      When I run `neoc install`
      Then stdout is "everything is installed"

    Scenario: Two native modules with one name are refused
      A script is allowed a native module by the name of its repository, so that would allow both.

      Given the release `v1.2.0` of `example/pears` has native modules for all its systems
      And `another/pears` has released `v1.0.0` with the files:
        | native.luau      | return nil                                                                          |
        | loom.config.luau | return { package = { name = "others" }, native = { systems = { "<my system>" } } } |
      And the release `v1.0.0` of `another/pears` has native modules for all its systems
      And I ran `neoc install example/pears`
      When I run `neoc install another/pears`
      Then it exits with status 1
      And stderr contains "`another/pears` and `example/pears` both have native code, and a permission for `pears` would be for both"
      And my project is as it was

    Scenario: No module for my system
      Given `example/pears` has released `v1.2.1` with the files:
        | native.luau      | return nil                                                                            |
        | loom.config.luau | return { package = { name = "pears" }, native = { systems = { "z80-sharp-mz700" } } } |
      And the release `v1.2.1` of `example/pears` has native modules for all its systems
      When I run `neoc install example/pears`
      Then it exits with status 1
      And stderr contains "has no native module for <my system>, only for z80-sharp-mz700"
      And my project is as it was

    Scenario: That there is no module for my system is known from `neoc.lock`
      Given the release `v1.2.0` of `example/pears` has native modules for all its systems
      And I ran `neoc install example/pears`
      And I deleted `neoc_packages`
      And I deleted the line with "<my system>" in `neoc.lock`
      When I run `neoc install --locked`
      Then it exits with status 1
      And stderr contains "has no native module for <my system>, only for z80-sharp-mz700"
      And the server was not asked for anything
      And my project is as it was

    @linux
    Scenario: A module for another C library is not one for my system
      Given `example/pears` has released `v1.2.1` with the files:
        | native.luau      | return nil                                                                                    |
        | loom.config.luau | return { package = { name = "pears" }, native = { systems = { "<my other C library>" } } } |
      And the release `v1.2.1` of `example/pears` has a native module for the system with the other C library only
      When I run `neoc install example/pears`
      Then it exits with status 1
      And stderr contains "has no native module for <my system>, only for <my other C library>"
      And my project is as it was

    Scenario: A native module that is not what it should be
      Given the release `v1.2.0` of `example/pears` has native modules that do not match their checksums
      When I run `neoc install example/pears`
      Then it exits with status 1
      And stderr contains "is not what it should be"
      And my project is as it was

  Rule: A package says what its native modules need

    A package lists the names under `needs` in `native`. If the program that installs or runs the package does not have all of them, the
    installation fails before the library is downloaded.

    Scenario: A package gets what it needs, and works
      Given `example/pears` has released `v1.0.0` with a native module that needs `{ "objects", "spawn" }`
      And a file `main.luau` containing:
        """
        print(require("@pears").count())
        """
      When I run `neoc install example/pears`
      Then the server was asked for a native module
      When I run `neoc --allow pears main.luau`
      Then stdout is "3"

    Scenario Outline: A package that needs more than there is, is refused
      Given `example/pears` has released `v1.0.0` with a native module that needs `<needs>`
      When a host that offers "<offers>" to native modules runs `neoc install example/pears`
      Then it exits with status 1
      And stderr contains "`example/pears@v1.0.0`: <reason>"
      And the server was not asked for a native module
      And my project is as it was

      Examples:
        | needs                                   | offers          | reason                                                     |
        | { "futures" }                           | objects         | it needs a newer version of neoc, for `futures`            |
        | { "objects", "new_objects" }            | objects         | it needs a newer version of neoc, for `new_objects`        |
        | { "objects" }                           |                 | it needs a newer version of neoc, for `objects`            |
        | { "objects", "loops" }                  | objects         | it needs a newer version of neoc, for `loops`              |
        | { "objects", "spawn" }                  | objects,wait    | it needs what is not offered by this program: `spawn`      |
        | { "listed_results", "several_results" } | several_results | it needs a newer version of neoc, for `listed_results`     |
        | { "objects", "objects_in_results" }     | objects         | it needs a newer version of neoc, for `objects_in_results` |

    Scenario: `neoc` refuses a name that it does not know
      Given `example/pears` has released `v1.0.0` with a native module that needs `{ "futures" }`
      When I run `neoc install example/pears`
      Then it exits with status 1
      And stderr contains "`example/pears@v1.0.0`: it needs a newer version of neoc, for `futures`"
      And my project is as it was

    Scenario: What a package needs is a list of names
      Given `example/pears` has released `v1.0.0` with a native module that needs `"objects"`
      When I run `neoc install example/pears`
      Then it exits with status 1
      And stderr contains "`needs` in `native` is not a list of names"
      And my project is as it was

    Scenario Outline: A package from `neoc.lock`, or one that is there already, is checked too
      Given `example/pears` has released `v1.0.0` with a native module that needs `{ "objects" }`
      And I ran `neoc install example/pears`
      And <state>
      When a host that offers "" to native modules runs `neoc install <arguments>`
      Then it exits with status 1
      And stderr contains "`example/pears@v1.0.0`: it needs a newer version of neoc, for `objects`"
      And the server was not asked for a native module
      And my project is as it was

      Examples:
        | state                      | arguments |
        | I deleted `neoc_packages`  | --locked  |
        | I deleted `neoc_packages`  |           |
        | I deleted `neoc_packages/github.com/example/pears@v1.0.0/pears/loom.config.luau` | --locked |
        | nothing has changed        | --locked  |
        | nothing has changed        |           |

  Rule: A failed install changes nothing

    Background:
      Given `example/plums` has released `v1.0.0` with the files:
        | init.luau | return 5 |
      And I ran `neoc install example/plums`

    Scenario Outline: What is not there says so
      Given `example/pears` has released `v1.0.0` with the files:
        | init.luau | return 1 |
      When I run `neoc install <package>`
      Then it exits with status 1
      And stderr contains "<error>"
      And my project is as it was

      Examples:
        | package              | error                                 |
        | example/apples       | no public repository `example/apples` |
        | example/pears@v3.0.0 | no public `example/pears@v3.0.0`      |
        | pears                | `pears` is not a repository on GitHub |

    Scenario Outline: A package with a mistake says what it is
      Given `example/pears` has released `v1.0.0` with the files:
        | <file> | <content> |
      When I run `neoc install example/pears`
      Then it exits with status 1
      And stderr contains "<error>"
      And my project is as it was

      Examples:
        | file             | content                                         | error                                                                      |
        | loom.config.luau | return { package = 1 }                          | example/pears@v1.0.0/loom.config.luau: `package` is not a table            |
        | loom.config.luau | return require("evil")                          | example/pears@v1.0.0/loom.config.luau: line 1: neoc does not run this file |
        | ../x.luau        | return 1                                        | not every system can have                                                  |
        | a/native.dll     | MZ                                              | has a native module among its files                                        |
        | aux.luau         | return 1                                        | not every system can have                                                  |

    Scenario: A package that needs one that is not there
      Given `example/pears` has released `v1.0.0`, which uses `example/figs@v1.0.0`
      When I run `neoc install example/pears`
      Then it exits with status 1
      And stderr contains "no public `example/figs@v1.0.0`"
      And my project is as it was

    Scenario: A repository that is not a package
      Given `example/pears` has released `v1.0.0` with only the file `README.md`
      When I run `neoc install example/pears`
      Then it exits with status 1
      And stderr contains "`example/pears@v1.0.0` is not a package: it has no file of Luau"
      And my project is as it was

    Scenario: A folder cannot be made
      Given `other/figs` has released `v1.0.0` with the files:
        | init.luau | return 1 |
      And `example/pears` has released `v1.0.0`, which uses `other/figs@v1.0.0`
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

    Scenario: Settings that neoc cannot change without running them
      Given `example/pears` has released `v1.0.0` with the files:
        | init.luau | return 1 |
      And I deleted `.luaurc`
      And a file `.config.luau` containing:
        """
        local aliases = {}
        return { luau = { aliases = aliases } }
        """
      When I run `neoc install example/pears`
      Then it exits with status 1
      And stderr contains ".config.luau: line 1: neoc does not run this file"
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
      And `loom.config.luau` contains "example/pears"
      And `loom.config.luau` contains "example/plums"

  Rule: The types of `@rust/std` fit neoc

    `neoc` has the module itself. The package has only its types, for editors and Luau's checker, and calls itself `rust`.

    Scenario: I get the types with one command
      Given `example/rust-types` has released the Luau types of `@rust/std` for my `neoc`
      And a file `main.luau` containing:
        """
        print(require("@rust/std").cmp.max(3, 7))
        """
      When I run `neoc install example/rust-types`
      Then `@rust` has the types of `@rust/std`
      And stderr is empty
      When I run `neoc -A main.luau`
      Then stdout is "7"

    Scenario: A mistake is found before the script runs
      Given the Luau types of `@rust/std` are installed in my project
      And a file `main.luau` containing:
        """
        --!strict
        local std = require("@rust/std")
        print(std.fs.read_to_string("pears.txt"))
        print(std.fs.read_to_strin("pears.txt"))
        """
      When I check `main.luau` with Luau's type checker
      Then it reports only line 4, with "read_to_strin"

    Scenario: An alias `rust` of my own stays
      Given `example/rust-types` has released the Luau types of `@rust/std` for my `neoc`
      And a file `.luaurc` containing:
        """
        { "aliases": { "rust": "./rust" } }
        """
      When I run `neoc install example/rust-types`
      Then it exits with status 1
      And stderr contains "already has an alias `rust` for something else. Remove it to use these types"
      And my project is as it was

    Scenario: Types that do not fit my neoc are pointed out
      Given my project has the Luau types of `@rust/std` for another version of `neoc`
      When I run `neoc install`
      Then it exits with status 0
      And stderr names both versions

    Scenario: The command that is pointed out gets the types that fit
      Given my project has the Luau types of `@rust/std` for another version of `neoc`
      And `example/rust-types` has released the Luau types of `@rust/std` for my `neoc`
      When I run the command that `neoc install` points out
      Then `@rust` has the types of `@rust/std`
      And stderr is empty

    Scenario: A package is not the types only because its repository is called `rust`
      Given `example/rust` has released `v1.0.0` with the files:
        | init.luau | return {} |
      When I run `neoc install example/rust`
      Then it exits with status 1
      And stderr contains "`rust` cannot be the name of a package"
      And my project is as it was

    Scenario: Only my project chooses the types
      Given `example/rust` has released `v1.0.0` with the files:
        | std.luau | return {} |
      And `example/pears` has released `v2.0.0`, which uses `example/rust@v1.0.0`
      When I run `neoc install example/pears`
      Then in `example/pears@v2.0.0` there is no `@rust`
      And `.luaurc` does not contain "rust"
      And stderr is empty
