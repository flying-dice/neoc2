Feature: Decide what a script may reach
  As someone who runs a script that I did not write
  I want to say what it may reach on my machine
  So that running it is not the same as trusting it with everything

  A script can calculate, print, read what you type or send to it, and load any Luau file that you can read, from which it also learns
  whether a file is there. It can ask about the program that runs it: its arguments and process ID, the system with the name of the computer,
  how long it has been running, its memory and its processors, and the paths of neoc, the current folder, the home folder and the folder for temporary files. It can end
  that program with a status of its own. For anything else it needs a permission:

  | permission    | what the script can do with it                                        | what else that means                                              |
  | `read`        | read files and folders                                                | on Linux, also the environment variables, in `/proc/self/environ` |
  | `write`       | create, change and delete files and folders                           | as good as `all`: it can change a file that you run later         |
  | `network`     | connect to others, let others connect, and look up addresses          |                                                                   |
  | `environment` | read and change environment variables, where many keep their passwords |                                                                   |
  | `programs`    | start other programs, or control them                                 | as good as `all`: neoc does not hold back what those programs do  |
  | `all`         | everything, also what neoc has no other permission for                |                                                                   |

  This is consent, not a sandbox. It holds back what scripts get from neoc, for the whole program and everything that it loads. A flaw in neoc
  or in a Rust crate can let a script do more, so code that may be hostile also needs the walls of the operating system around it.

  Background:
    Given a file `prices.txt` containing:
      """
      pears 3
      """
    And a file `main.luau` containing:
      """
      local std = require("@rust/std")
      print("open")
      print(std.fs.read_to_string("prices.txt"))
      """

  Rule: A script reaches only what I allow

    Scenario: A refusal says what was refused, where, and how to allow it
      When I run `neoc main.luau`
      Then it exits with status 1
      And stdout is "open"
      And stderr contains "main.luau:3: 'read_to_string' needs a permission. To allow it, run neoc with --allow=read"

    Scenario Outline: What I allow works
      When I run `neoc --allow=<permissions> main.luau`
      Then it exits with status 0
      And it prints a line containing "pears 3"

      Examples:
        | permissions  |
        | read         |
        | network,read |
        | all          |

    Scenario: One permission does not bring another
      Given a file `main.luau` containing:
        """
        require("@rust/std").fs.remove_file("prices.txt")
        """
      When I run `neoc --allow=read main.luau`
      Then it exits with status 1
      And stderr contains "--allow=write"

    Scenario: A script can go on without what was refused
      Given a file `main.luau` containing:
        """
        local std = require("@rust/std")
        print(pcall(std.fs.read_to_string, "prices.txt") == false)
        """
      When I run `neoc main.luau`
      Then stdout is "true"

    Scenario: Another file gets no more than the script
      Given a file `helper.luau` containing:
        """
        return require("@rust/std").fs.read_to_string("prices.txt")
        """
      And a file `main.luau` containing:
        """
        print(require("./helper"))
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "helper.luau:1:"
      And stderr contains "--allow=read"

    @next
    Scenario: What reaches nothing needs no permission
      Given a file `main.luau` containing:
        """
        local stock = require("@rust/std").collections.BTreeMap.new()
        stock:insert("pears", 3)
        print(stock:len())
        local minute = require("@lute/time").duration.minutes(1)
        print(minute:toMilliseconds(), minute:toMicroseconds(), minute:toNanoseconds())
        """
      When I run `neoc main.luau`
      Then stdout is:
        """
        1
        60000	60000000	60000000000
        """

  Rule: Only the person who runs neoc gives permissions

    neoc never asks, so a script without a terminal does not wait for an answer.

    Scenario: Flags behind the script are for the script, and allow nothing
      When I run `neoc main.luau --allow=all`
      Then it exits with status 1
      And stderr contains "--allow=read"

    Scenario: A permission that does not exist is a mistake, not ignored
      When I run `neoc --allow=reed main.luau`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "there is no permission `reed`"
      And stderr contains "read, write, network, environment, programs, all"
