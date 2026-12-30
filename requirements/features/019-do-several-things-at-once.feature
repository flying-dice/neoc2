Feature: Do several things at once
  As a script author
  I want to wait for several things together
  So that my script finishes sooner, and still reads like ordinary code

  A task is a Luau coroutine. A package brings the functions that run tasks, as any other [functions of neoc](021-use-a-native-module.feature):
  here the example `nursery`. Tasks of one script take turns: one goes on until it waits or ends, and
  nothing interrupts it, so no other task changes a value until it waits, or starts or resumes one itself.

  A wait suspends the coroutine that waits. If a script makes a coroutine of its own and resumes that itself, it gets control back
  as soon as the coroutine waits. If something else resumes that then, the wait returns early with what it was given. When the time is up, the
  coroutine is resumed once more, wherever it waits by then. To cancel a coroutine does not end its wait: the script still goes on until the time is up.

  While a script is busy, what it has asked of the system goes on. It then gets the results in an order that is always the same. Times that have
  run out meanwhile come last.

  The main part of a script is a task as any other. An error that nothing catches is told at once. neoc exits with status 1 only if nothing else was left to do then. A time
  that has just run out counts as something left, so a script that fails right after `task.wait` exits with status 0.

  Background:
    Given the folder `nursery` has the example `nursery` as a package

  Scenario: Others go on while one waits
    Given a file `main.luau` containing:
      """
      local task = require("./nursery")
      local start = os.clock()
      for _, name in { "pears", "apples", "plums" } do
        task.spawn(function()
          task.wait(0.2)
          print(name)
        end)
      end
      print("open")
      task.wait(0.3)
      print(os.clock() - start < 0.55)
      """
    When I run `neoc --allow nursery main.luau`
    Then stdout is:
      """
      open
      pears
      apples
      plums
      true
      """

  Scenario: A script ends when nothing is left to do
    Given a file `main.luau` containing:
      """
      local task = require("./nursery")
      task.delay(0.05, print, "closed")
      print("open")
      """
    When I run `neoc --allow nursery main.luau`
    Then it exits with status 0
    And stdout is:
      """
      open
      closed
      """

  Scenario: An error that nothing in a task catches is told, and the others go on
    Given a file `main.luau` containing:
      """
      local task = require("./nursery")
      task.delay(0.05, function()
        error("no pears")
      end)
      task.wait(0.1)
      print("closed")
      """
    When I run `neoc --allow nursery main.luau`
    Then it exits with status 0
    And stdout is "closed"
    And stderr contains "main.luau:3: no pears"

  Scenario: What is no time is an error
    Given a file `main.luau` containing:
      """
      local task = require("./nursery")
      print(select(2, pcall(task.delay, { seconds = 1 }, print)))
      """
    When I run `neoc --allow nursery main.luau`
    Then stdout is "invalid type table passed into task.delay"

  Scenario: Others go on while one waits for a native function or for input
    Given the folder `pears` has the native module
    And the folder `ledger` has the example `ledger` as a package
    And a file `main.luau` containing:
      """
      local task = require("./nursery")
      local ledger = require("./ledger")
      local pears = require("./pears/native")
      task.spawn(function()
        pears.ripen(300)
        print("closed")
      end)
      task.spawn(function()
        ledger.read_input()
        print("read")
      end)
      print("open")
      """
    When I run `neoc --allow ledger,nursery,pears main.luau`
    Then stdout is:
      """
      open
      read
      closed
      """

  Scenario: Tasks go on also after an error of the script itself
    Given a file `main.luau` containing:
      """
      local task = require("./nursery")
      task.delay(0.05, print, "closed")
      error("no pears")
      """
    When I run `neoc --allow nursery main.luau`
    Then it exits with status 0
    And stdout is "closed"
    And stderr contains "main.luau:3: no pears"

  Scenario Outline: The last thing to run decides the status
    Given a file `main.luau` containing:
      """
      local task = require("./nursery")
      <script>
      """
    When I run `neoc --allow nursery main.luau`
    Then it exits with status <status>
    And stderr contains "no pears"

    Examples:
      | script                                | status |
      | task.defer(error, "no pears")         | 1      |
      | task.defer(print) error("no pears")   | 0      |
      | task.wait(0.01) error("no pears")     | 0      |

  Scenario: A coroutine that something else resumes goes on early
    Given a file `main.luau` containing:
      """
      local task = require("./nursery")
      local waiting = task.spawn(function()
        print(task.wait(0.05))
        print(coroutine.yield() >= 0.05)
      end)
      coroutine.resume(waiting, "early")
      """
    When I run `neoc --allow nursery main.luau`
    Then it exits with status 0
    And stdout is:
      """
      early
      true
      """

  Scenario: What is cancelled does not go on
    Given a file `main.luau` containing:
      """
      local task = require("./nursery")
      local waiting = task.spawn(function()
        coroutine.finally(coroutine.running(), function(how) print(how) end)
        task.wait(0.05)
        print("never")
      end)
      coroutine.close(waiting)
      print("closed")
      """
    When I run `neoc --allow nursery main.luau`
    Then stdout is:
      """
      cancelled
      closed
      """

  Scenario: What waits for nothing does not hold up the end
    Given a file `main.luau` containing:
      """
      print("open")
      coroutine.yield()
      print("closed")
      """
    When I run `neoc --allow nursery main.luau`
    Then it exits with status 0
    And stdout is "open"

  Scenario: Waiting is refused where Luau cannot wait
    Given a file `main.luau` containing:
      """
      local task = require("./nursery")
      print(pcall(table.sort, { 2, 1 }, function(a, b)
        task.wait()
        return a < b
      end))
      """
    When I run `neoc --allow nursery main.luau`
    Then stdout is "false	attempt to yield across metamethod/C-call boundary"

  Rule: A Rust developer offers async functions as they are

    Background:
      Given the Rust function `async fn fetch(name: &str, milliseconds: u32) -> Result<String, LoadError>`

    Scenario: A script calls one like any other, and other tasks go on
      Given a file `main.luau` containing:
        """
        local start = os.clock()
        local left = 3
        for _, name in { "pears", "apples", "plums" } do
          coroutine.wrap(function()
            print(fetch(name, 200))
            left -= 1
            if left == 0 then print(os.clock() - start < 0.55) end
          end)()
        end
        """
      When I run the script
      Then it prints a line containing "fresh plums"
      And it prints a line containing "true"

    Scenario: A script can catch its error and read the code and message
      Given a file `main.luau` containing:
        """
        local ok, error = pcall(fetch, "figs", 1)
        print(ok, error.code, error.message)
        """
      When I run the script
      Then stdout is "false	not_found	there are no figs"
