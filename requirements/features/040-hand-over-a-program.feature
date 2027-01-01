Feature: Hand over a program
  As a script author
  I want to hand over a finished program as one file
  So that whoever gets it can run it, also without neoc

  `neoc bundle` makes a file for another neoc, and `neoc build` a program for the same kind of system, which needs no neoc. Both have the script, all that
  it loads, and its data. Whatever cannot be in there is an error before anything is shipped. [The guide](http://pages.beluga-sirius.net/neoc2-docs-9678d1/hand-over-a-program.html) says more.

  A bundle is never unpacked, and its scripts get nothing of the disk around it. It has no native module yet, so there is nothing that it needs a
  [permission](017-decide-what-a-script-may-reach.feature) for.

  Rule: Both forms run without the project

    Scenario Outline: A program with a package, an alias and data
      Given a file `shop/neoc.json` containing:
        """
        {}
        """
      And a file `shop/.luaurc` containing:
        """
        { "aliases": { "pears": "./neoc_packages/github.com/example/pears@v1.2.0/pears" } }
        """
      And a file `shop/neoc_packages/github.com/example/pears@v1.2.0/pears/init.luau` containing:
        """
        return require("@self/count") + 1
        """
      And a file `shop/neoc_packages/github.com/example/pears@v1.2.0/pears/count.luau` containing:
        """
        return 2
        """
      And a file `shop/data/greeting.txt` containing:
        """
        "Hello" \ ü
        """
      And a file `shop/src/main.luau` containing:
        """
        print(require("pears"), (string.match(require("../data/greeting.txt"), "[^\r\n]+")))
        print(select(2, ...))
        """
      When I run `neoc <command> shop/src/main.luau --asset shop/data --output <file>`
      Then it exits with status 0
      And stderr is empty
      And it prints a line containing "asset   data/greeting.txt"
      And it prints a line containing "it needs no permission"
      When only `<file>` is left, in another folder
      And I run <run>
      Then it exits with status 0
      And stderr is empty
      And stdout is:
        """
        3	"Hello" \ ü
        two words	--help	-A	--
        """

      Examples:
        | command | file      | run                                               |
        | bundle  | shop.neoc | `neoc shop.neoc "two words" --help -A --`         |
        | build   | shop.exe  | the program `shop.exe "two words" --help -A --`   |

    Scenario Outline: The status of the script is that of the program
      Given a file `main.luau` containing:
        """
        print("open")
        error("sold out")
        """
      When I run `neoc <command> main.luau --output <file>`
      And only `<file>` is left, in another folder
      And I run <run>
      Then it exits with status 1
      And stdout is "open"
      And stderr contains "main.luau:2: sold out"

      Examples:
        | command | file      | run                      |
        | bundle  | shop.neoc | `neoc shop.neoc`         |
        | build   | shop.exe  | the program `shop.exe`   |

    Scenario Outline: The files around it stay out of reach, whatever is allowed
      Given a file `main.luau` containing:
        """
        for _, path in { "./plugin", "./secret", "../secret", "./pears/native" } do
          print(path, (pcall(require, path)))
        end
        """
      And a file `plugin.luau` containing:
        """
        return 1
        """
      When I run `neoc <command> main.luau --include plugin.luau --output <file>`
      Then it exits with status 0
      And it prints a line containing "main.luau:2: only the running program knows"
      When only `<file>` is left, in another folder
      Given a file `secret.luau` containing:
        """
        return 1
        """
      And the folder `pears` has the native module
      And the environment variable `NEOC_ALLOW` is "pears"
      When I run <run>
      Then it exits with status 0
      And stdout is:
        """
        ./plugin	true
        ./secret	false
        ../secret	false
        ./pears/native	false
        """

      Examples:
        | command | file      | run                         |
        | bundle  | shop.neoc | `neoc -A shop.neoc`         |
        | build   | shop.exe  | the program `shop.exe -A`   |

    Scenario Outline: A module that only the running program knows, by an alias
      Given a file `.luaurc` containing:
        """
        { "aliases": { "plugin": "./plugin" } }
        """
      And a file `main.luau` containing:
        """
        local name = "@plugin"
        print(require(name))
        """
      And a file `plugin.luau` containing:
        """
        #!/usr/bin/env lute
        local options = { require = "a field" }
        local function require(name)
          return "my own " .. name
        end
        return options.require .. ", " .. require("./no-file")
        """
      # Neither the field nor the function of its own loads anything, so the plugin needs no --include.
      When I run `neoc bundle plugin.luau`
      Then it exits with status 0
      When I run `neoc <command> main.luau --include plugin.luau --output <file>`
      Then it exits with status 0
      And it prints a line containing "file    .luaurc, "
      When only `<file>` is left, in another folder
      And I run <run>
      Then it exits with status 0
      And stderr is empty
      And stdout is "a field, my own ./no-file"

      Examples:
        | command | file      | run                      |
        | bundle  | shop.neoc | `neoc shop.neoc`         |
        | build   | shop.exe  | the program `shop.exe`   |

    Scenario Outline: Data that only the running program knows
      Given a file `main.luau` containing:
        """
        for _, name in { "one", "two" } do
          print(name, (string.match(require("./data/" .. name .. ".json"), "%d+")))
        end
        """
      And a file `data/one.json` containing:
        """
        { "price": 1 }
        """
      And a file `data/two.json` containing:
        """
        { "price": 2 }
        """
      When I run `neoc <command> main.luau --asset data --output <file>`
      Then it exits with status 0
      And it prints a line containing "main.luau:2: only the running program knows"
      When only `<file>` is left, in another folder
      And I run <run>
      Then it exits with status 0
      And stderr is empty
      And stdout is:
        """
        one	1
        two	2
        """

      Examples:
        | command | file      | run                      |
        | bundle  | shop.neoc | `neoc shop.neoc`         |
        | build   | shop.exe  | the program `shop.exe`   |

    Scenario: A bundle says what is in it
      Given a file `main.luau` containing:
        """
        print("ran")
        """
      When I run `neoc bundle main.luau`
      And I run `neoc bundle --show main.neoc`
      Then it exits with status 0
      And it prints a line containing "script  main.luau, "
      And it prints a line containing "It has no native module, so it needs no permission."

  Rule: What would not run elsewhere is found before it is shipped

    Scenario Outline: A native module is refused
      Given the folder `pears` has the native module
      And a file `main.luau` containing:
        """
        print("open")
        if false then require("./pears/native") end
        """
      When I run `neoc <command> main.luau --output shop.exe`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "main.luau:2: require("./pears/native"): `pears` is a native module"
      When I run `neoc shop.exe`
      Then stderr contains "shop.exe: "

      Examples:
        | command |
        | bundle  |
        | build   |

    Scenario Outline: Something else is missing
      Given a file `main.luau` containing:
        """
        <script>
        """
      And a file `broken.luau` containing:
        """
        local = 1
        """
      When I run `neoc bundle main.luau`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "<problem>"

      Examples:
        | script                      | problem                                        |
        | require("./gone")           | could not resolve child component "gone"       |
        | require("@gone")            | @gone is not a valid alias                     |
        | require("./broken")         | broken.luau:1: Expected identifier             |
        | pcall(require, "./broken")  | only the running program knows                 |

    Scenario: A file outside of the project is refused
      Given a file `shop/main.luau` containing:
        """
        return require("../shared")
        """
      And a file `shared.luau` containing:
        """
        return 1
        """
      When I run `neoc bundle shop/main.luau`
      Then it exits with status 1
      And stderr contains "--root can name one that has both"
      When I run `neoc bundle shop/main.luau --root .`
      Then it exits with status 0
      And it prints a line containing "script  shop/main.luau"

    Scenario: A file that is there is not replaced by accident
      Given a file `main.luau` containing:
        """
        print("ran")
        """
      And a file `main.neoc` containing:
        """
        print("mine")
        """
      When I run `neoc bundle main.luau`
      Then it exits with status 1
      And stderr contains "--force replaces it"
      When I run `neoc main.neoc`
      Then stdout is "mine"
      When I run `neoc bundle main.luau --force`
      And I run `neoc main.neoc`
      Then stdout is "ran"

  Rule: The commands keep the contract of the command line

    Scenario Outline: They say how to use them
      When I run `neoc <command> --help`
      Then it exits with status 0
      And stderr is empty
      And it prints a line containing "usage: neoc <command> "

      Examples:
        | command |
        | bundle  |
        | build   |

    Scenario Outline: A wrong command line makes nothing
      When I run `neoc <arguments>`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "<problem>"
      And stderr contains "usage: neoc b"
      And stderr does not contain "secret"

      Examples:
        | arguments                                        | problem                                   |
        | bundle                                           | no FILE is named                          |
        | build main.luau other.luau                       | only one FILE can be named                |
        | build --token=secret main.luau                   | there is no option `--token=…`            |
        | bundle a.luau --output --force                   | --output: nothing is named                |
        | bundle a.luau --output new.neoc --show old.neoc  | --show takes one BUNDLE and nothing else  |
        | bundle --show old.neoc --token=secret            | --show takes one BUNDLE and nothing else  |

    Scenario Outline: The command behind a flag says where it belongs
      When I run `neoc -A <command>`
      Then it exits with status 1
      And stderr contains "The command `<command>` has to be the first argument"

      Examples:
        | command |
        | bundle  |
        | build   |

    Scenario: A script can still be called like a command
      Given a file `build` containing:
        """
        print("my script")
        """
      When I run `neoc ./build`
      Then stdout is "my script"

    Scenario: A damaged bundle does not run
      Given a file `main.luau` containing:
        """
        print("ran")
        """
      When I run `neoc bundle main.luau`
      And the last byte of `main.neoc` is lost
      And I run `neoc main.neoc`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "the bundle is damaged"
