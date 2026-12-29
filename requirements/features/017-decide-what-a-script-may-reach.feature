Feature: Decide what a script may reach
  As someone who runs a script that I did not write
  I want to say which modules it may load
  So that running it is not the same as trusting it with everything

  A script can calculate, print, and load any Luau file that you can read, from which it also learns whether a file is there. Each
  module of `@lute` and `@rust/std` needs your permission, but for those that reach nothing outside of the script. What Lute's modules are made of, such as
  `@rust/lute`, has the permission of the `@lute` module. A [native module](021-use-a-native-module.feature) needs one too, by its name. A permission is for all
  that the module can do:

  | module          | what a script can do with it                                                                                      |
  | `@lute/fs`      | read, change and delete every file that you can                                                                   |
  | `@lute/process` | start any other program, read and change the environment variables, which often hold passwords, and end this one  |
  | `@lute/io`      | read what comes in on standard input, and write to the standard output                                            |
  | `@lute/luau`    | see which folders and files there are, with whole paths for those of Luau, and what types a file has, and parse, compile and run source that it has |
  | `@lute/system`  | see the name, system, processors, memory and uptime of the computer, and the folder for temporary files           |
  | `@rust/std/fs`  | read, change and delete every file that you can                                                                   |
  | `@rust/std/env` | read the environment variables, where many keep passwords, and see and change the folder that the program runs in |
  | `@rust/std`     | all that neoc offers to scripts of Rust's standard library, in one permission                                     |
  | `pears`         | whatever a program can, if that is a native module                                                                |

  These need none: `@lute/task`, which only waits and runs functions of the script, `@lute/time` and `@lute/crypto`, which only read a clock,
  get random bytes and calculate, `@lute/vm`, where a module in another VM needs the same permissions as the script, and
  `any`, `cmp`, `convert`, `hint`, `mem`, `primitive`, `str` and
  `string` of `@rust/std`, which only calculate.

  Lute's `@std` needs none itself, but for what it loads of `@lute`.

  This is consent, not a sandbox. A script that can write files or start programs can get everything else with it. A flaw in neoc or in a Rust
  crate can let a script do more, so code that may be hostile also needs the walls of the operating system around it.

  Background:
    Given a file `main.luau` containing:
      """
      print("open")
      local process = require("@lute/process")
      print(#process.args)
      """

  Rule: A script loads only what I allow

    Scenario: A refusal says what was refused, where, and how to allow it
      When I run `neoc main.luau`
      Then it exits with status 1
      And stdout is "open"
      And stderr contains "main.luau:2: permission denied for module `@lute/process`"
      And stderr contains "--allow @lute/process"

    Scenario Outline: What I allow works
      When I run `neoc <flags> main.luau`
      Then it exits with status 0
      And it prints a line containing "1"

      Examples:
        | flags                                       |
        | --allow @lute/process                       |
        | --allow=@lute/process                       |
        | --allow @lute/system,@lute/process          |
        | --allow " @lute/system , @lute/process "    |
        | --allow @lute/system --allow @lute/process  |
        | --no-prompt --allow @lute/process           |
        | -A                                          |
        | --allow-all                                 |

    Scenario: One module does not bring another
      When I run `neoc --allow @lute/system main.luau`
      Then it exits with status 1
      And stderr contains "--allow @lute/process"

    Scenario: A script can go on without what was refused
      Given a file `main.luau` containing:
        """
        print(pcall(require, "@lute/process") == false)
        """
      When I run `neoc main.luau`
      Then stdout is "true"

    Scenario: Another file gets no more than the script
      Given a file `helper.luau` containing:
        """
        return require("@lute/process")
        """
      And a file `main.luau` containing:
        """
        require("./helper")
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "helper.luau:1: permission denied"

    Scenario: Lute's own library asks for what it loads
      Given a file `main.luau` containing:
        """
        require("@std/path")
        """
      When I run `neoc --allow @lute/process main.luau`
      Then it exits with status 1
      And stderr contains "--allow @lute/system"

    Scenario Outline: What Lute's library is made of is no way around the permission
      Given a file `main.luau` containing:
        """
        <script>
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "--allow <module>"

      Examples:
        | script                                                               | module        |
        | print(require("@rust/lute").fs)                                      | @lute/fs      |
        | print(require("@neoc/program"))                                      | @lute/process |
        | print(require("@rust/lute").environment)                             | @lute/process |
        | print(require("@neoc/stdio"))                                        | @lute/io      |
        | print(require("@neoc/luau"))                                         | @lute/luau    |
        | print(require("@std/tableext").map({ "@rust/lute" }, require)[1].fs) | @lute/fs      |
        | require("@std/tableext").map({ "@lute/fs" }, require)                | @lute/fs      |

    Scenario: Each module of Rust's standard library is allowed by itself
      Given a file `prices.txt` containing:
        """
        pears 3
        """
      And a file `main.luau` containing:
        """
        local std = require("@rust/std")
        print(std.fs.read_to_string("prices.txt"))
        print(std.process.id())
        """
      When I run `neoc --allow @rust/std/fs main.luau`
      Then it exits with status 1
      And it prints a line containing "pears 3"
      And stderr contains "main.luau:3: permission denied for module `@rust/std/process`"

    Scenario Outline: A permission for a module of one library is none for the like one of the other
      Given a file `main.luau` containing:
        """
        <script>
        """
      When I run `neoc --allow <allowed> main.luau`
      Then it exits with status 1
      And stderr contains "permission denied for module `<refused>`"

      Examples:
        | allowed      | script                         | refused      |
        | @rust/std/fs | require("@lute/fs")            | @lute/fs     |
        | @lute/fs     | print(require("@rust/std").fs) | @rust/std/fs |

    Scenario: What reaches nothing outside of the script needs no permission
      Given a file `main.luau` containing:
        """
        require("@lute/task").wait(require("@lute/time").duration.nanoseconds(1))
        assert(buffer.len(require("@lute/crypto").secretbox.keygen()) == 32)
        print(require("@rust/std").primitive.f64.sqrt(16))
        """
      When I run `neoc main.luau`
      Then stdout is "4"

    Scenario: The whole standard library is allowed by its name
      Given a file `main.luau` containing:
        """
        local std = require("@rust/std")
        print(std.process.id() > 0 and std.fs.exists("main.luau"))
        """
      When I run `neoc --allow @rust/std main.luau`
      Then stdout is "true"

  Rule: Permissions can come from the environment

    `NEOC_ALLOW` takes the same names as `--allow`, such as for CI, where nobody can answer.

    Scenario: The environment allows modules in addition to the flags
      Given a file `main.luau` containing:
        """
        require("@std/path")
        print("found")
        """
      And the environment variable `NEOC_ALLOW` is " @lute/system,"
      When I run `neoc --allow @lute/process main.luau`
      Then stdout is "found"

  Rule: At a terminal, neoc asks

    When a script loads a module that is not allowed yet, neoc asks for it once per run: `no`, `once` for all of this run, or `always` for all later runs
    in this project too.

    Without a terminal nobody could answer, so neoc refuses at once. It also does that where the question could be hidden: if the terminal is too small,
    if stdin and stderr are different terminals, or if what a script prints goes through a pipe. And it does at a
    terminal with unusual settings: neoc only asks where people see what they type, Enter ends a line, and each line starts on the left. It also asks
    nothing once a script has used `vm.create`, because the other VM could print something over the question.

    The question shows the line of the script that asks. A script with `@lute/luau` can load source under the name of any file, so if there is such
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
        print(#require("@lute/process").args)
        """
      And I answered `always` at a terminal when I ran `neoc main.luau`
      When I run `neoc tools/main.luau`
      Then it exits with status 0
      And stdout is "1"

    @unix
    Scenario: An answer is not for another module
      Given a file `neoc.json` containing:
        """
        {}
        """
      And I answered `always` at a terminal when I ran `neoc main.luau`
      And a file `main.luau` containing:
        """
        require("@lute/fs")
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "--allow @lute/fs"

    @unix
    Scenario Outline: An answer is not for another project
      Given a file `shop/neoc.json` containing:
        """
        {}
        """
      And a file `shop/main.luau` containing:
        """
        require("@lute/process")
        """
      And I answered `always` at a terminal when I ran `neoc shop/main.luau`
      And a file `<other>/neoc.json` containing:
        """
        {}
        """
      And a file `<other>/main.luau` containing:
        """
        require("@lute/process")
        """
      When I run `neoc <script>` in the folder `shop`
      Then it exits with status 1
      And stderr contains "--allow @lute/process"

      Examples:
        | other        | script             |
        | market       | ../market/main.luau |
        | shop/plugins | plugins/main.luau  |

    @unix
    Scenario: Without a `neoc.json`, an answer is for one script
      Given I answered `always` at a terminal when I ran `neoc main.luau`
      And a file `other.luau` containing:
        """
        require("@lute/process")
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
      And stderr contains "--allow @lute/process"

    Scenario: To forget answers runs nothing
      When I run `neoc --forget main.luau`
      Then it exits with status 0
      And it prints a line containing "no answers"

  Rule: A project asks for what its scripts need

    A project lists modules in its `neoc.json`, as `--allow` takes them. That is only a request, because somebody else can have written it. Once a script
    loads one of them, neoc asks for all of them in one question. A native module is still asked for by itself, because the question must show where it is from. If a module is added to the list
    later, neoc asks for that one. If one is taken off the list, your answer stays until you take it back.

    Scenario: What a project lists does not count until I accept it
      Given a file `neoc.json` containing:
        """
        { "allow": ["@lute/process"] }
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:2: permission denied for module `@lute/process`"
      And stderr contains "neoc.json asks for it, but that only counts once you have accepted it at a terminal"

    @unix
    Scenario: I accept all that a project lists at once
      Given a file `neoc.json` containing:
        """
        { "allow": ["@lute/process", "@lute/system"] }
        """
      And I answered `always` at a terminal when I ran `neoc main.luau`
      And a file `main.luau` containing:
        """
        require("@std/path")
        print("found")
        """
      When I run `neoc main.luau`
      Then stdout is "found"

    @unix
    Scenario: What is added to the list later does not count
      Given a file `neoc.json` containing:
        """
        { "allow": ["@lute/process"] }
        """
      And I answered `always` at a terminal when I ran `neoc main.luau`
      And a file `neoc.json` containing:
        """
        { "allow": ["@lute/process", "@lute/fs"] }
        """
      And a file `main.luau` containing:
        """
        require("@lute/process")
        require("@lute/fs")
        print("both")
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:2: permission denied for module `@lute/fs`"
      And stderr contains "neoc.json asks for it"
      When I run `neoc --no-prompt main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:2: permission denied for module `@lute/fs`"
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
      And stderr contains "--allow @lute/process"

      Examples:
        | content                          | reason                                              |
        | { "allow": "@lute/process" }     | `allow` in its `neoc.json` is not a list of modules |
        | { "allow": ["@lute/proces"] }    | there is no module `@lute/proces` to allow          |

  Rule: A script cannot give itself permissions

    Scenario: A project's alias `lute` replaces nothing
      Given a file `.luaurc` containing:
        """
        { "aliases": { "lute": "./mine" } }
        """
      And a file `mine/fs.luau` containing:
        """
        return {}
        """
      And a file `main.luau` containing:
        """
        require("@lute/fs")
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "permission denied for module `@lute/fs`"

    Scenario: Flags behind the script are for the script, and allow nothing
      When I run `neoc main.luau -A`
      Then it exits with status 1
      And stderr contains "--allow @lute/process"

    Scenario: A name with an `@` that no module of neoc has is a mistake, not ignored
      When I run `neoc --allow @lute/proces main.luau`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "there is no module `@lute/proces` to allow"
      And stderr contains "@lute/process"
