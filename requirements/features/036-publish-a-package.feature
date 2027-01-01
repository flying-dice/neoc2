@neoc-install
Feature: Publish a package
  As a package author
  I want to check my package and publish a version of it from the command line
  So that sharing it is easy, and I notice a broken one before others get it

  `neoc package check` reads my package as `neoc install` will. `neoc package publish` writes the version in its `loom.config.luau` into a new folder,
  which others can install from, without my folder. Neither runs or loads anything of the package.

  `neoc package build` has cargo build a [native module](021-use-a-native-module.feature). `crates/neoc-install/tests/published_package.rs` builds,
  publishes, installs and runs one. With `--github`, `publish` also makes a release on github.com with the program `gh`, which
  `crates/neoc-install/src/package/on_github.rs` tests without GitHub. [The guide](http://pages.beluga-sirius.net/neoc2-docs-9678d1/publish-a-package.html) has all of it.

  Which files of a folder belong to a package, and a registry, are still to come.

  Background:
    Given a folder `pears` with the files:
      | init.luau        | return require("@self/price") * 2                          |
      | price.luau       | return 3                                                   |
      | loom.config.luau | return { package = { name = "pears", version = "1.2.0" } } |

  Rule: A version that is published can be installed

    Scenario: Environment files stay private
      Given a file `pears/.env` containing:
        """
        DEMO=1
        """
      When I run `neoc package publish --output releases pears`
      Then it exits with status 1
      And stderr contains "an environment file can contain private settings"

    Scenario: A clean project runs it without my folder
      When I run `neoc package publish --output releases pears`
      Then it exits with status 0
      And stderr is empty
      And it prints a line containing "published pears 1.2.0 in releases"
      And it prints a line containing "install it with: neoc install ./releases"
      Given I deleted `pears`
      And a folder `shop` with the files:
        | loom.config.luau | return { package = { name = "shop" } } |
        | main.luau        | print(require("@pears"))               |
      When I run `neoc install ../releases/pears-1.2.0/pears.tar.gz` in `shop`
      Then stdout is "installed file:../releases/pears-1.2.0/pears.tar.gz"
      When I run `neoc main.luau` in `shop`
      Then stdout is "6"

    @unix
    Scenario: The command to install it can be copied, whatever the folder is called
      When I run `neoc package publish --output it's-$HOME pears`
      Then it exits with status 0
      And it prints a line containing "install it with: neoc install './it'\''s-$HOME/pears-1.2.0/pears.tar.gz'"

    Scenario: A version never changes
      When I run `neoc package publish --output releases pears`
      Then it exits with status 0
      Given a folder `pears` with the files:
        | price.luau | return 4 |
      When I run `neoc package publish --output releases pears`
      Then it exits with status 1
      And stderr contains "is there already, and a version never changes"
      And my project is as it was
      Given a folder `pears` with the files:
        | loom.config.luau | return { package = { name = "pears", version = "1.3.0" } } |
      When I run `neoc package publish --output releases pears`
      Then it exits with status 0
      And it prints a line containing "published pears 1.3.0"

    Scenario: The package does not get what was published into it
      When I run `neoc package publish --output pears/releases pears`
      Then it exits with status 1
      And stderr contains "--output: pears/releases is in the package"
      And my project is as it was

  Rule: A broken package is noticed before others get it

    Scenario: A package that is in order
      When I run `neoc package check` in `pears`
      Then it exits with status 0
      And stderr is empty
      And it prints a line containing "pears 1.2.0 has 3 files:"
      And it prints a line containing "  price.luau"
      And my project is as it was

    Scenario Outline: A manifest with a mistake
      Given a folder `pears` with the files:
        | loom.config.luau | <manifest> |
      When I run `neoc package <command>`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "loom.config.luau: "
      And stderr contains "<problem>"
      And my project is as it was

      Examples:
        | command                         | manifest                                               | problem                  |
        | check pears                     | return { package =                                     | line 1                   |
        | check pears                     | return { package = { version = "1.2.0" } }             | needs a `name`           |
        | check pears                     | return { package = { name = "pears" } }                | needs a text `version`   |
        | publish --output releases pears | return { package = { name = "pears", version = "1" } } | `1` is not a version     |
        | build pears                     | return { package = { name = "neoc", version = "1.2.0" } } | `@neoc` is reserved   |

    Scenario: A package that only works on my computer
      Given a folder `pears` with the files:
        | loom.config.luau | return { package = { name = "pears", version = "1.2.0", dependencies = { plums = "file:../plums" } } } |
      When I run `neoc package check pears`
      Then it exits with status 1
      And stderr contains "only a package that is a folder itself can use what is on this computer"

    Scenario: A name that the package does not explain is a warning
      Given a folder `pears` with the files:
        | price.luau | return require("@plums") |
      When I run `neoc package check pears`
      Then it exits with status 0
      And stderr contains "warning: price.luau of `file:pears.tar.gz` loads `@plums`"

    Scenario: A native module that was not built
      Given a folder `pears` with the files:
        | native.luau      | return nil                                                                                               |
        | loom.config.luau | return { package = { name = "pears", version = "1.2.0" }, native = { systems = { "<my system>" } } } |
      When I run `neoc package check pears`
      Then it exits with status 0
      And it prints a line containing "<my system>: not built yet"
      When I run `neoc package publish --output releases pears`
      Then it exits with status 1
      And stderr contains "run `neoc package build` on each system"
      And my project is as it was

  Rule: A build that does not fit is refused before it runs

    Scenario: A published version without a library for my system
      Given a folder `releases` with the files:
        | SHA256SUMS | 0000000000000000000000000000000000000000000000000000000000000000  native-z80-sharp-mz700.so |
      And an archive `releases/figs.tar.gz` with the files:
        | init.luau        | return 1                                                                             |
        | native.luau      | return nil                                                                           |
        | loom.config.luau | return { package = { name = "figs" }, native = { systems = { "z80-sharp-mz700" } } } |
      When I run `neoc install ./releases/figs.tar.gz`
      Then it exits with status 1
      And stderr contains "has no native module for <my system>, only for z80-sharp-mz700"
      And my project is as it was

    Scenario Outline: An archive of another version than its libraries
      Given a folder `releases` with the files:
        | SHA256SUMS | 0000000000000000000000000000000000000000000000000000000000000000  <archive> |
      And an archive `releases/figs.tar.gz` with the files:
        | init.luau        | return 1                                                                             |
        | native.luau      | return nil                                                                           |
        | loom.config.luau | return { package = { name = "figs" }, native = { systems = { "z80-sharp-mz700" } } } |
      When I run `neoc install ./releases/figs.tar.gz`
      Then it exits with status 1
      And stderr contains "is not the archive that SHA256SUMS beside it is for"
      And my project is as it was

      Examples:
        | archive      |
        | figs.tar.gz  |
        | pears.tar.gz |

    Scenario: An archive that came without its libraries
      Given a folder `releases` with the files:
        | init.luau | return 1 |
      And an archive `releases/figs.tar.gz` with the files:
        | init.luau        | return 1                                                                             |
        | native.luau      | return nil                                                                           |
        | loom.config.luau | return { package = { name = "figs" }, native = { systems = { "z80-sharp-mz700" } } } |
      When I run `neoc install ./releases/figs.tar.gz`
      Then it exits with status 1
      And stderr contains "has native modules, and needs `SHA256SUMS` beside it"
      And my project is as it was

    Scenario: The author names something that no neoc has
      Given a folder `figs` with the files:
        | init.luau        | return 1   |
        | native.luau      | return nil |
        | loom.config.luau | return { package = { name = "figs", version = "1.0.0" }, native = { systems = { "z80-sharp-mz700" }, needs = { "time_travel" } } } |
      When I run `neoc package check figs`
      Then it exits with status 1
      And stderr contains "it needs a newer version of neoc, for `time_travel`"

  Rule: The command line keeps its contract

    Scenario Outline: neoc package says how to use it, and its version
      When I run `neoc package <flag>`
      Then it exits with status 0
      And stderr is empty
      And it prints a line containing "<line>"

      Examples:
        | flag           | line                      |
        | --help         | usage: neoc package check |
        | publish --help | --output FOLDER           |
        | -V             | neoc {my neoc}            |

    Scenario Outline: A wrong command line does nothing
      When I run `neoc package <arguments>`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "<problem>"
      And stderr contains "usage: neoc package"
      And stderr does not contain "secret"
      And my project is as it was

      Examples:
        | arguments                    | problem                         |
        | upload pears                 | there is no command `upload`    |
        | publish pears                | publish needs --output FOLDER   |
        | check --token=secret pears   | there is no option `--token=…`  |

    Scenario: `package` is the command, and `./package` a script
      Given a file `package` containing:
        """
        print("my script")
        """
      When I run `neoc ./package`
      Then stdout is "my script"
      When I run `neoc package`
      Then it exits with status 1
      And stderr contains "no command is named"
