Feature: Rely on the command line
  As a developer who runs neoc by hand and in CI
  I want the command line to behave the same every time
  So that my scripts and pipelines can depend on it

  What the script prints goes to stdout, what neoc has to say about a problem to stderr. The status is 0 when all went well, and 1 when something
  failed, also for a command line that neoc cannot make sense of. A script can end with a status of its own, and a signal that ends neoc is seen as that signal.
  [The contract](http://pages.beluga-sirius.net/neoc2-docs-9678d1/command-line.html) says it all.

  Other features have more: [what a failing script says](001-run-a-script.feature), [scripts without any
  package](013-run-scripts-without-lute.feature), [refused permissions](017-decide-what-a-script-may-reach.feature) and [failed
  installs](009-install-packages.feature).

  Scenario Outline: neoc says how to use it
    When I run `neoc <flag>`
    Then it exits with status 0
    And stderr is empty
    And it prints a line containing "neoc [--no-native] [--allow MODULE,...] [-A] [--no-prompt] FILE [ARGUMENT...]"
    And it prints a line containing "NEOC_ALLOW"
    And it prints a line containing "neoc init [FOLDER]"
    And it prints a line containing "A script with such a name runs as `./init` or `./install`."

    Examples:
      | flag   |
      | -h     |
      | --help |

  Scenario Outline: neoc says its version
    When I run `neoc <flag>`
    Then it exits with status 0
    And stderr is empty
    And stdout is "neoc" and the version

    Examples:
      | flag      |
      | -V        |
      | --version |

  Scenario: Help and version behind the script are for the script
    Given a file `main.luau` containing:
      """
      print(...)
      """
    When I run `neoc main.luau -h --help -V --version`
    Then it exits with status 0
    And stdout is "main.luau	-h	--help	-V	--version"

  Scenario Outline: A wrong command line says what is wrong, and runs nothing
    Given a file `main.luau` containing:
      """
      print("ran")
      """
    When I run `neoc <arguments>`
    Then it exits with status 1
    And stdout is empty
    And stderr contains "<problem>"
    And stderr contains "usage: neoc"
    And stderr does not contain "secret"

    Examples:
      | arguments               | problem                              |
      |                         | no FILE is named                     |
      | -A                      | no FILE is named                     |
      | --forget                | no FILE is named                     |
      | --alow main.luau        | there is no option `--alow`          |
      | --token=secret main.luau | there is no option `--token=…`      |
      | --no-native=secret main.luau | there is no option `--no-native=…` |
      | -- main.luau            | there is no option `--`              |
      | --allow                 | --allow: no module is named          |
      | --allow= main.luau      | --allow: no module is named          |

  Scenario: A script gets its arguments as they were written
    Given a file `main.luau` containing:
      """
      for place, argument in { ... } do
        print(place .. " [" .. argument .. "]")
      end
      """
    When I run `neoc main.luau "two  words" "" -x --allow=all -- "../a b/c.txt"`
    Then stdout is:
      """
      1 [main.luau]
      2 [two  words]
      3 []
      4 [-x]
      5 [--allow=all]
      6 [--]
      7 [../a b/c.txt]
      """

  Scenario: A script in a folder with spaces runs from there
    Given a file `my shop/sub folder/main.luau` containing:
      """
      print(require("./price"), ...)
      """
    And a file `my shop/sub folder/price.luau` containing:
      """
      return 3
      """
    When I run `neoc "my shop/sub folder/main.luau"`
    Then stdout is "3	my shop/sub folder/main.luau"

  Scenario: A file with a bare name runs
    Given a file `tool` containing:
      """
      print("tool")
      """
    When I run `neoc tool`
    Then stdout is "tool"

  Scenario: A bare word that names no file is no command either
    When I run `neoc run main.luau`
    Then it exits with status 1
    And stdout is empty
    And stderr contains "There is also no command `run`"

  Scenario Outline: A command behind a flag says where it belongs
    When I run `neoc -A <command>`
    Then it exits with status 1
    And stdout is empty
    And stderr contains "The command `<command>` has to be the first argument"

    Examples:
      | command |
      | init    |
      | install |
      | package |

  Scenario Outline: A missing file that is named like a path is only a missing file
    When I run `neoc <file>`
    Then it exits with status 1
    And stderr contains "<file>: "
    And stderr does not contain "no command"

    Examples:
      | file      |
      | gone.luau |
      | ./gone    |

  Scenario: What a script prints and what goes wrong are kept apart
    Given a file `main.luau` containing:
      """
      print("out")
      error("wrong")
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stdout is "out"
    And stderr contains "wrong"

  Scenario: Without a terminal a refusal does not wait for stdin
    Given the folder `pears` has the native module
    And a file `main.luau` containing:
      """
      require("./pears/native")
      """
    When I run `neoc main.luau` while stdin stays open and says nothing
    Then it exits with status 1
    And stdout is empty
    And stderr contains "--allow pears"
    And stderr does not contain "> "

  Scenario: A project runs without a terminal
    Given a file `shop/.luaurc` containing:
      """
      { "aliases": { "data": "./data" } }
      """
    And the folder `shop/pears` has the native module
    And a file `shop/data/fruits.luau` containing:
      """
      return { "pears", "plums" }
      """
    And a file `shop/src/price.luau` containing:
      """
      return 3
      """
    And a file `shop/src/main.luau` containing:
      """
      local pears = require("../pears/native")
      print(table.concat(require("@data/fruits"), ", "))
      print(require("./price"), (select(2, ...)), pears.count())
      """
    When I run `neoc --allow pears shop/src/main.luau "ripe pears"`
    Then it exits with status 0
    And stderr is empty
    And stdout is:
      """
      pears, plums
      3	ripe pears	3
      """

  Scenario: What is for `neoc` is no argument of the script
    Given a file `the shop/main.luau` containing:
      """
      print(...)
      """
    When I run `neoc --allow pears --no-native main.luau pears --no-native` in the folder `the shop`
    Then stdout is "main.luau	pears	--no-native"

  Scenario: One odd argument does not keep a script from the others
    Given a file `main.luau` containing:
      """
      print(select("#", ...) .. " " .. select(3, ...))
      """
    When I run `neoc main.luau` with an argument that is not UTF-8, and then `pears`
    Then stdout is "3 pears"

  # Only Unix lets a folder go while a program is in it. Elsewhere this only runs the script by its full path.
  Scenario Outline: A script runs in a folder that is gone
    Given a file `main.luau` containing:
      """
      print("open")
      """
    When I run `neoc` with the <kind> path of `main.luau` in a folder that was deleted
    Then stdout is "open"

    Examples:
      | kind     |
      | full     |
      | relative |

  @unix
  Scenario Outline: A signal ends a busy script
    Given the folder `ledger` has the example `ledger` as a package
    And a file `main.luau` containing:
      """
      print("busy")
      require("./ledger").flush_output()
      while true do end
      """
    When I run `neoc --allow ledger main.luau` and send it `<signal>` once it has printed
    Then `<signal>` has ended it

    Examples:
      | signal  |
      | SIGINT  |
      | SIGTERM |

  Rule: `neoc init` writes a first script, and never changes a file that is there

    The script needs no package. Folders that are missing are made, and other files in the folder do not matter.

    Scenario: A new script runs
      When I run `neoc init "my projects/hello"`
      Then it exits with status 0
      And stderr is empty
      And it prints a line containing "created main.luau"
      And it prints a line containing "Run it with: neoc "
      When I run `neoc "my projects/hello/main.luau"`
      Then it exits with status 0
      And stderr is empty
      And stdout is "Hello from neoc"

    Scenario: Without a folder, the script comes into the current one
      Given a file `hello/notes.txt` containing:
        """
        my notes
        """
      When I run `neoc init` in the folder `hello`
      Then it exits with status 0
      And the file `hello/notes.txt` is:
        """
        my notes
        """
      When I run `neoc main.luau` in the folder `hello`
      Then stdout is "Hello from neoc"

    Scenario: A second time changes nothing
      When I run `neoc init hello`
      Then it exits with status 0
      Given a file `hello/main.luau` containing:
        """
        print("my edit")
        """
      When I run `neoc init hello`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "hello: already there: main.luau. Nothing was written."
      And the file `hello/main.luau` is:
        """
        print("my edit")
        """

    @unix
    Scenario: A link is not followed, also if it leads nowhere
      Given a file `hello/notes.txt` containing:
        """
        my notes
        """
      And a link `hello/main.luau` to `../elsewhere.luau`
      When I run `neoc init hello`
      Then it exits with status 1
      And stderr contains "already there: main.luau"
      And there is no `elsewhere.luau`

    Scenario: A file is no folder for a script
      Given a file `hello` containing:
        """
        mine
        """
      When I run `neoc init hello`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "hello: "
      And the file `hello` is:
        """
        mine
        """

    Scenario: `init` is the command, and `./init` a script
      Given a file `init` containing:
        """
        print("my script")
        """
      When I run `neoc ./init`
      Then stdout is "my script"
      And there is no `main.luau`
      When I run `neoc init`
      Then it prints a line containing "created main.luau"

    Scenario Outline: neoc init says how to use it, and its version
      When I run `neoc init <flag>`
      Then it exits with status 0
      And stderr is empty
      And it prints a line containing "<line>"
      And there is no `main.luau`

      Examples:
        | flag      | line                         |
        | -h        | usage: neoc init [FOLDER]    |
        | --help    | usage: neoc init [FOLDER]    |

    Scenario Outline: neoc init has the version of neoc
      When I run `neoc init <flag>`
      Then it exits with status 0
      And stderr is empty
      And stdout is "neoc" and the version

      Examples:
        | flag      |
        | -V        |
        | --version |

    Scenario Outline: A wrong command line writes nothing
      When I run `neoc init <arguments>`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "<problem>"
      And stderr contains "usage: neoc init"
      And stderr does not contain "secret"
      And there is no `main.luau`
      And there is no `hello`

      Examples:
        | arguments            | problem                        |
        | --force hello        | there is no option `--force`   |
        | hello --token=secret | there is no option `--token=…` |
        | hello other          | `init` takes only one FOLDER   |

  Rule: The installer keeps the same contract

    @neoc-install
    Scenario Outline: neoc install says how to use it, and its version
      When I run `neoc install <flag>`
      Then it exits with status 0
      And stderr is empty
      And it prints a line containing "<line>"

      Examples:
        | flag      | line                      |
        | -h        | usage: neoc install       |
        | --help    | NEOC_GITHUB_URL           |
        | -V        | neoc {my neoc}            |
        | --version | neoc {my neoc}            |

    @neoc-install
    Scenario Outline: A wrong command line installs nothing
      When I run `neoc install <arguments>`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "<problem>"
      And stderr contains "usage: neoc install"
      And stderr does not contain "secret"
      And my project is as it was

      Examples:
        | arguments                 | problem                      |
        | --force                   | there is no option `--force` |
        | --locked https://example.com/pears.tgz?token=secret | --locked takes no package |
        | --token=secret | there is no option `--token=…` |
        | --locked=secret | there is no option `--locked=…` |
        | example/pears https://me:secret@example.com/figs.tgz | only one package can be named |

    @neoc-install
    Scenario: `install` is the command, and `./install` a script
      Given a file `install` containing:
        """
        print("my script")
        """
      When I run `neoc ./install`
      Then stdout is "my script"
      When I run `neoc install`
      Then it exits with status 0
      And stdout is "nothing to install"

    @neoc-install
    @unix
    Scenario Outline: A signal ends an install
      When I send `<signal>` to `neoc install example/pears` while the server does not answer
      Then `<signal>` has ended it
      And the server's connection is closed

      Examples:
        | signal  |
        | SIGINT  |
        | SIGTERM |
