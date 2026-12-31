Feature: Decide what a script may reach
  As someone who runs a script that I did not write
  I want to say which modules it may load
  So that running it is not the same as trusting it with everything

  A script can calculate, print, and load any Luau file that you can read, from which it also learns whether a file is there. Each
  [native module](021-use-a-native-module.feature) needs your permission, by its name. That is so for every package, whatever a project calls it. neoc
  has no modules of its own. The one other permission is for what neoc itself does for a package. A permission is for all that the module can do:

  | name          | what a script can do with it                                                                     |
  | `pears`       | whatever a program can, if that is a native module                                               |
  | `@neoc/stdio` | get the types of source from standard input, as `typeofModule("-")` of a package that offers it  |

  This is consent, not a sandbox. A script that can write files or start programs can get everything else with it. A flaw in neoc or in a Rust
  crate can let a script do more, so code that may be hostile also needs the walls of the operating system around it.

  Background:
    Given the folder `pears` has the native module
    And the folder `plums` has the native module
    And a file `main.luau` containing:
      """
      print("open")
      local pears = require("./pears/native")
      print(pears.count() > 0)
      """

  Rule: A script loads only what I allow

    Scenario: A refusal says what was refused, where, and how to allow it
      When I run `neoc main.luau`
      Then it exits with status 1
      And stdout is "open"
      And stderr contains "main.luau:2: permission denied for module `pears` from pears/native.luau"
      And stderr contains "--allow pears"

    Scenario Outline: What I allow works
      When I run `neoc <flags> main.luau`
      Then it exits with status 0
      And it prints a line containing "true"

      Examples:
        | flags                         |
        | --allow pears                 |
        | --allow=pears                 |
        | --allow plums,pears           |
        | --allow " plums , pears "     |
        | --allow plums --allow pears   |
        | --allow @neoc/stdio,pears     |
        | --no-prompt --allow pears     |
        | -A                            |
        | --allow-all                   |

    Scenario: One module does not bring another
      When I run `neoc --allow plums main.luau`
      Then it exits with status 1
      And stderr contains "--allow pears"

    Scenario: A script can go on without what was refused
      Given a file `main.luau` containing:
        """
        print(pcall(require, "./pears/native") == false)
        """
      When I run `neoc main.luau`
      Then stdout is "true"

    Scenario: Another file gets no more than the script
      Given a file `helper.luau` containing:
        """
        return require("./pears/native")
        """
      And a file `main.luau` containing:
        """
        require("./helper")
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "helper.luau:1: permission denied"

    Scenario Outline: No way to a module is one around the permission
      Given a file `main.luau` containing:
        """
        <script>
        """
      And a file `.luaurc` containing:
        """
        { "aliases": { "fruit": "./pears" } }
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "permission denied for module `pears`"

      Examples:
        | script                                                                          |
        | print(require("@fruit/native"))                                                 |
        | print(setmetatable({}, { __index = function(_, path) return require(path) end })["./pears/native"]) |
        | print(coroutine.wrap(function() return require("./pears/native") end)())         |
        | pcall(require, "./pears/native") print(require("./plums/../pears/native"))       |

    Scenario: Each native module is allowed by itself
      Given a file `main.luau` containing:
        """
        print("pears", require("./pears/native").count())
        print("plums", require("./plums/native").count())
        """
      When I run `neoc --allow pears main.luau`
      Then it exits with status 1
      And stdout is "pears	3"
      And stderr contains "main.luau:2: permission denied for module `plums`"

    Scenario Outline: A permission for a native module is none for the like one of neoc, or the other way around
      Given the folder `stdio` has the native module
      And the folder `nursery` has the example `nursery` as a package
      And a file `main.luau` containing:
        """
        <script>
        """
      When I run `neoc --allow nursery,<allowed> main.luau`
      Then it exits with status 1
      And stderr contains "permission denied for module `<refused>`"

      Examples:
        | allowed     | script                                  | refused     |
        | @neoc/stdio | require("./stdio/native")               | stdio       |
        | stdio       | require("./nursery").type_of_module("-") | @neoc/stdio |

    Scenario: A package reads source from standard input only with the permission of neoc for it
      Given the folder `nursery` has the example `nursery` as a package
      And a file `main.luau` containing:
        """
        print(require("./nursery").type_of_module("-").head[1].tag)
        """
      When I run `neoc --allow nursery main.luau` with this input:
        """
        return 3
        """
      Then it exits with status 1
      And stdout is empty
      And stderr contains "main.luau:1: permission denied for module `@neoc/stdio`"
      And stderr contains "--allow @neoc/stdio"
      When I run `neoc --allow nursery,@neoc/stdio main.luau` with this input:
        """
        return 3
        """
      Then it exits with status 0
      And stdout is "number"

  Rule: Permissions can come from the environment

    `NEOC_ALLOW` takes the same names as `--allow`, such as for CI, where nobody can answer.

    Scenario: The environment allows modules in addition to the flags
      Given a file `main.luau` containing:
        """
        assert(require("./pears/native") and require("./plums/native"))
        print("found")
        """
      And the environment variable `NEOC_ALLOW` is " plums,"
      When I run `neoc --allow pears main.luau`
      Then stdout is "found"

  Rule: At a terminal, neoc asks

    When a script loads a module that is not allowed yet, neoc asks for it once per run: `no`, `once` for all of this run, or `always` for all later runs
    in this project too.

    Without a terminal nobody could answer, so neoc refuses at once. It also does that where the question could be hidden: if the terminal is too small,
    if stdin and stderr are different terminals, or if what a script prints goes through a pipe. And it does at a
    terminal with unusual settings: neoc only asks where people see what they type, Enter ends a line, and each line starts on the left. It also asks
    nothing once a script has made another VM, because the other VM could print something over the question.

    The question shows the line of the script that asks. A script with a package for that can load source under the name of any file, so if there is such
    source with that name, the question says so and leaves the line out. After very many names of such sources, neoc no longer keeps
    them, and leaves the line out every time.

    All but the first line of the question must fit on the terminal.

    Scenario: Without a terminal a script does not wait for an answer
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr does not contain "[n]o"

  Rule: I answer once for a project

    A project is the nearest folder with a `neoc.json`, from the one with the script outwards. `{}` in that file is enough. Without one, `always` is for that script only. The
    question shows which of the two it is. A script that comes through a pipe can be another one each time, so for it neoc keeps and uses no answers.

    An answer is for one module. For a native module it is also for where that is from: all releases of a repository are one source, but a package from
    anywhere else needs a new answer once its content has changed. That holds within a run too, also for `once`. `--allow` and `NEOC_ALLOW` are for the
    name, wherever the module is from. An answer that neoc has kept counts without a terminal too, and with `--no-prompt`.

    Each answer is a small file in your own configuration: in `neoc/permissions` in the folder `$XDG_CONFIG_HOME` if that is a full path, else in `~/.config`,
    and on Windows in `%APPDATA%`. Answers do not count, and none are kept, if the folder with those of the project belongs to somebody else, if others can write to it, or if neoc
    cannot tell. On Windows, the system and its administrators are no others.

    An answer is for a path: another project that is put there later has it too, and one that has moved is asked about again. So before you put another project in the same
    place, take your answers back with `neoc --forget` and a script of the old one.

    @unix
    Scenario: I am not asked again after `always`
      Given a file `neoc.json` containing:
        """
        {}
        """
      And a file `tools/main.luau` containing:
        """
        print(require("../pears/native").count() > 0)
        """
      And I answered `always` at a terminal when I ran `neoc main.luau`
      When I run `neoc tools/main.luau`
      Then it exits with status 0
      And stdout is "true"

    @unix
    Scenario: An answer is not for another module
      Given a file `neoc.json` containing:
        """
        {}
        """
      And I answered `always` at a terminal when I ran `neoc main.luau`
      And a file `main.luau` containing:
        """
        require("./plums/native")
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "--allow plums"

    @unix
    Scenario Outline: An answer is not for another project
      Given a file `shop/neoc.json` containing:
        """
        {}
        """
      And the folder `shop/pears` has the native module
      And the folder `<other>/pears` has the native module
      And a file `shop/main.luau` containing:
        """
        require("./pears/native")
        """
      And I answered `always` at a terminal when I ran `neoc shop/main.luau`
      And a file `<other>/neoc.json` containing:
        """
        {}
        """
      And a file `<other>/main.luau` containing:
        """
        require("./pears/native")
        """
      When I run `neoc <script>` in the folder `shop`
      Then it exits with status 1
      And stderr contains "--allow pears"

      Examples:
        | other        | script             |
        | market       | ../market/main.luau |
        | shop/plugins | plugins/main.luau  |

    @unix
    Scenario: Without a `neoc.json`, an answer is for one script
      Given I answered `always` at a terminal when I ran `neoc main.luau`
      And a file `other.luau` containing:
        """
        require("./pears/native")
        """
      When I run `neoc main.luau`
      Then it exits with status 0
      When I run `neoc other.luau`
      Then it exits with status 1

    @unix
    Scenario Outline: A native module from another source needs a new answer, also if it has the same name
      Given the folder `neoc_packages/<first>/pears` has the native module
      And the folder `neoc_packages/<second>/pears` has the native module
      And a file `neoc.json` containing:
        """
        { "allow": ["pears"] }
        """
      And a file `main.luau` containing:
        """
        print(require("./neoc_packages/<first>/pears/native").count())
        """
      And I answered `always` at a terminal when I ran `neoc main.luau`
      And a file `main.luau` containing:
        """
        print(require("./neoc_packages/<second>/pears/native").count())
        """
      When I run `neoc main.luau`
      Then it exits with status <status>

      Examples:
        | first                               | second                              | status |
        | github.com/example/pears@v1.2.0     | github.com/example/pears@v1.3.0     | 0      |
        | github.com/example/pears@v1.2.0     | github.com/other/pears@v1.2.0       | 1      |
        | other/pears/pears@0123456789abcdef  | other/pears/pears@fedcba9876543210  | 1      |

    @unix
    Scenario: I take my answers for a project back
      Given I answered `always` at a terminal when I ran `neoc main.luau`
      When I run `neoc --forget main.luau`
      Then it exits with status 0
      And it prints a line containing "main.luau"
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "--allow pears"

    Scenario: To forget answers runs nothing
      When I run `neoc --forget main.luau`
      Then it exits with status 0
      And it prints a line containing "no answers"

  Rule: A project asks for what its scripts need

    A project lists modules in its `neoc.json`, as `--allow` takes them. That is only a request, because somebody else can have written it. Once a script
    loads one of them, neoc asks for that one by itself, because the question must show where it is from. If a module is added to the list
    later, neoc asks for that one. If one is taken off the list, your answer stays until you take it back.

    Scenario: What a project lists does not count until I accept it
      Given a file `neoc.json` containing:
        """
        { "allow": ["pears"] }
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:2: permission denied for module `pears`"
      And stderr contains "neoc.json asks for it, but that only counts once you have accepted it at a terminal"

    @unix
    Scenario: I accept each module that a project lists by itself
      Given a file `neoc.json` containing:
        """
        { "allow": ["pears", "plums"] }
        """
      And I answered `always` at a terminal when I ran `neoc main.luau`
      And a file `main.luau` containing:
        """
        print(require("./pears/native").count())
        require("./plums/native")
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stdout is "3"
      And stderr contains "main.luau:2: permission denied for module `plums`"
      And stderr contains "neoc.json asks for it"

    @unix
    Scenario: What is added to the list later does not count
      Given a file `neoc.json` containing:
        """
        { "allow": ["pears"] }
        """
      And I answered `always` at a terminal when I ran `neoc main.luau`
      And a file `neoc.json` containing:
        """
        { "allow": ["pears", "plums"] }
        """
      And a file `main.luau` containing:
        """
        local _ = require("./pears/native")
        local _ = require("./plums/native")
        print("both")
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:2: permission denied for module `plums`"
      And stderr contains "neoc.json asks for it"
      When I run `neoc --no-prompt main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:2: permission denied for module `plums`"
      Given I answered `always` at a terminal when I ran `neoc main.luau`
      When I run `neoc main.luau`
      Then stdout is "both"

    Scenario Outline: A list that neoc cannot use is a warning, and allows nothing
      Given a file `neoc.json` containing:
        """
        <content>
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stdout is "open"
      And stderr contains "warning: "
      And stderr contains "<reason>"
      And stderr contains "--allow pears"

      Examples:
        | content                      | reason                                              |
        | { "allow": "pears" }         | `allow` in its `neoc.json` is not a list of modules |
        | { "allow": ["@neoc/stdin"] } | there is no module `@neoc/stdin` to allow           |

  Rule: A script cannot give itself permissions

    Scenario: A project's alias `neoc` replaces no permission
      Given the folder `nursery` has the example `nursery` as a package
      And a file `.luaurc` containing:
        """
        { "aliases": { "neoc": "./mine" } }
        """
      And a file `mine/stdio.luau` containing:
        """
        return "mine"
        """
      And a file `main.luau` containing:
        """
        print(require("@neoc/stdio"))
        require("./nursery").type_of_module("-")
        """
      When I run `neoc --allow nursery main.luau`
      Then it exits with status 1
      And stdout is "mine"
      And stderr contains "permission denied for module `@neoc/stdio`"

    Scenario: Flags behind the script are for the script, and allow nothing
      When I run `neoc main.luau -A`
      Then it exits with status 1
      And stderr contains "--allow pears"

    Scenario: A name with an `@` that no module of neoc has is a mistake, not ignored
      When I run `neoc --allow @neoc/stdin main.luau`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "there is no module `@neoc/stdin` to allow"
      And stderr contains "@neoc/stdio"
