Feature: Try code and run tests
  As a script author
  I want to run a line of code or my test files without setting anything up
  So that I get a clear pass or fail, by hand and in CI

  A test is an ordinary script that fails with an error, such as that of `assert`. Each file runs in a VM of its own, and neoc adds no functions for tests.
  For both commands, any error that nothing catches is a failure, also one in a task, which [the status of a script](http://pages.beluga-sirius.net/neoc2-docs-9678d1/command-line.html#the-status-of-a-script) leaves out.
  A file whose code checks nothing still passes: neoc cannot tell what it was meant to check.

  Rule: `neoc eval` runs code from the command line

    Scenario: Code prints
      When I run `neoc eval "print('hello')"`
      Then it exits with status 0
      And stdout is "hello"
      And stderr is empty

    Scenario: Code that fails says where
      When I run `neoc eval "print('open') error('no pears')"`
      Then it exits with status 1
      And stdout is "open"
      And stderr contains "(eval):1: no pears"

    Scenario: Code that is not valid Luau does not run
      When I run `neoc eval "print('open') local = 1"`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "(eval):1:"

    Scenario: Code gets what is behind it
      When I run `neoc eval --no-native "print(...)" "two  words" --help -- -A`
      Then it exits with status 0
      And stdout is "(eval)	two  words	--help	--	-A"

    Scenario: Code finds modules from the current folder
      Given a file `shop/price.luau` containing:
        """
        return 3
        """
      When I run `neoc eval "print(require('./price'))"` in the folder `shop`
      Then stdout is "3"

    Scenario Outline: Without code there is no success
      When I run `neoc eval <arguments>`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "<problem>"
      And stderr contains "usage: neoc eval"

      Examples:
        | arguments          | problem                         |
        |                    | no CODE is named                |
        | -A                 | no CODE is named                |
        | ""                 | there is nothing to run in CODE |
        | " -- print(1)"     | there is nothing to run in CODE |
        | --forget print(1)  | there is no option `--forget`   |
        | --alow print(1)    | there is no option `--alow`     |

    Scenario: Code needs the same permissions as a script
      Given the folder `pears` has the native module
      When I run `neoc eval require('./pears/native')` while stdin stays open and says nothing
      Then it exits with status 1
      And stdout is empty
      And stderr contains "(eval):1: permission denied for module `pears`"
      When I run `neoc eval --allow pears "print(require('./pears/native').count())"`
      Then it exits with status 0
      And stdout is "3"

    Scenario: An error in a task is a failure
      Given the folder `nursery` has the example `nursery` as a package
      When I run `neoc eval --allow nursery "require('./nursery').wait(0.01) error('no pears')"`
      Then it exits with status 1
      And stderr contains "no pears"

    Scenario: Code can end with a status of its own
      Given the folder `ledger` has the example `ledger` as a package
      When I run `neoc eval --allow ledger "require('./ledger').exit(7)"`
      Then it exits with status 7

  Rule: `neoc test` runs the files that I name

    Background:
      Given a file `good.luau` containing:
        """
        print("checking")
        assert(1 + 1 == 2)
        """
      And a file `bad.luau` containing:
        """
        local sum = 1 + 1
        assert(sum == 3, "the sum is wrong")
        """

    Scenario: All files pass
      When I run `neoc test good.luau ./good.luau`
      Then it exits with status 0
      And stderr is empty
      And stdout is:
        """
        checking
        passed good.luau
        checking
        passed ./good.luau
        2 passed, 0 failed
        """

    Scenario: A file that fails does not keep the others from running
      When I run `neoc test bad.luau good.luau`
      Then it exits with status 1
      And stderr contains "./bad.luau:2"
      And stderr contains "the sum is wrong"
      And stdout is:
        """
        failed bad.luau
        checking
        passed good.luau
        1 passed, 1 failed
        """

    Scenario Outline: What cannot be a test fails
      Given a file `<file>` containing:
        """
        <source>
        """
      When I run `neoc test <selected> good.luau`
      Then it exits with status 1
      And stderr contains "<problem>"
      And it prints a line containing "failed <selected>"
      And it prints a line containing "1 passed, 1 failed"

      Examples:
        | file           | source          | selected     | problem                                                |
        | empty.luau     |                 | empty.luau   | empty.luau: there is no code in it                     |
        | comments.luau  | -- assert(true) | comments.luau | comments.luau: there is no code in it                 |
        | wrong.luau     | local = 1       | wrong.luau   | wrong.luau:1:                                          |
        | other.luau     | print(1)        | gone.luau    | gone.luau:                                             |
        | tests/one.luau | print(1)        | tests        | tests: it is a folder. Name the files in it            |

    Scenario Outline: An empty or unclear selection runs nothing
      When I run `neoc test <arguments>`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "<problem>"
      And stderr contains "usage: neoc test"
      And stderr does not contain "secret"

      Examples:
        | arguments                 | problem                       |
        |                           | no FILE is named              |
        | --no-prompt               | no FILE is named              |
        | -- good.luau              | there is no option `--`       |
        | good.luau --token=secret  | an option is behind a FILE    |
        | --token=secret good.luau  | there is no option `--token=…` |
        | --forget good.luau        | there is no option `--forget` |

    Scenario: Each file gets the same arguments behind its name
      Given a file `one.luau` containing:
        """
        print(...)
        """
      And a file `two.luau` containing:
        """
        print(...)
        """
      When I run `neoc test one.luau two.luau -- "two  words" --allow -- x`
      Then it exits with status 0
      And stdout is:
        """
        one.luau	two  words	--allow	--	x
        passed one.luau
        two.luau	two  words	--allow	--	x
        passed two.luau
        2 passed, 0 failed
        """

    Scenario: Files share no modules
      Given a file `counter.luau` containing:
        """
        return { count = 0 }
        """
      And a file `count.luau` containing:
        """
        local counter = require("./counter")
        counter.count += 1
        assert(counter.count == 1)
        """
      When I run `neoc test count.luau count.luau`
      Then it exits with status 0

    Scenario: A test needs the same permissions as any script
      Given the folder `pears` has the native module
      And a file `count.luau` containing:
        """
        assert(require("./pears/native").count() == 3)
        """
      When I run `neoc test count.luau good.luau` while stdin stays open and says nothing
      Then it exits with status 1
      And stderr contains "count.luau:1: permission denied for module `pears`"
      And it prints a line containing "failed count.luau"
      And it prints a line containing "passed good.luau"
      When I run `neoc test --allow pears count.luau`
      Then it exits with status 0
      And stderr is empty

    Scenario: A wrong permission is told once, and nothing runs
      When I run `neoc test --allow @rust/std good.luau bad.luau`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "--allow: there is no module `@rust/std` to allow"

    Scenario Outline: An error that the status of a script leaves out is a failure
      Given the folder `nursery` has the example `nursery` as a package
      And a file `later.luau` containing:
        """
        local task = require("./nursery")
        return { fail = function() task.delay(0.1, function() error("no pears") end) end }
        """
      And a file `tasks.luau` containing:
        """
        local task = require("./nursery")
        <script>
        """
      When I run `neoc --allow nursery tasks.luau`
      Then it exits with status 0
      When I run `neoc test --allow nursery tasks.luau good.luau`
      Then it exits with status 1
      And stderr contains "no pears"
      And it prints a line containing "failed tasks.luau"
      And it prints a line containing "passed good.luau"

      Examples:
        | script                              |
        | task.wait(0.01) error("no pears")   |
        | task.defer(print) error("no pears") |
        | task.create_vm("./later").fail()    |

    Scenario: A test that ends neoc is no success
      Given the folder `ledger` has the example `ledger` as a package
      And a file `exit.luau` containing:
        """
        require("./ledger").exit(0)
        """
      When I run `neoc test --allow ledger exit.luau good.luau`
      Then it exits with status 1
      And stderr contains "exit.luau: it ended neoc with status 0"
      And stdout is "failed exit.luau"

  Rule: Both are commands only as the first argument

    Scenario Outline: A command says how to use it, and its version
      When I run `neoc <command> --help`
      Then it exits with status 0
      And stderr is empty
      And it prints a line containing "usage: neoc <command>"
      When I run `neoc <command> --version`
      Then it exits with status 0
      And stdout is "neoc" and the version

      Examples:
        | command |
        | eval    |
        | test    |

    Scenario Outline: A script with the name of a command still runs
      Given a file `<command>` containing:
        """
        print("my script")
        """
      When I run `neoc ./<command>`
      Then stdout is "my script"
      When I run `neoc --no-native <command>`
      Then stdout is "my script"

      Examples:
        | command |
        | eval    |
        | test    |

    Scenario: A command behind a flag says where it belongs
      When I run `neoc -A test good.luau`
      Then it exits with status 1
      And stdout is empty
      And stderr contains "The command `test` has to be the first argument"
