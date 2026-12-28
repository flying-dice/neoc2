Feature: Do several things at once
  As a script author
  I want to wait for several things together
  So that my script finishes sooner, and still reads like ordinary code

  A task is a Luau coroutine. The functions are those of Lute's `task`. Tasks of one script take turns: one goes on until it waits or ends, and
  nothing interrupts it, so no other task changes a value until it waits, or starts or resumes one itself.

  A wait suspends the coroutine that waits, as in Lute. If a script makes a coroutine of its own and resumes that itself, it gets control back
  as soon as the coroutine waits. If something else resumes that then, the wait returns early with what it was given. When the time is up, the
  coroutine is resumed once more, wherever it waits by then. To cancel a coroutine does not end its wait: the script still goes on until the time is up.

  While a script is busy, what it has asked of the system goes on. It then gets the results in the order of Lute: first of other VMs, then of files, of stdin and of programs. Times that have
  run out meanwhile come last. Changes that `fs.watch` tells of come with the files. If the last thing before the script was busy was the result of a file, Linux gives Lute files before changes,
  and neoc gives what was ready first.

  The main part of a script is a task as any other. An error that nothing catches is told at once. neoc exits with status 1 only if nothing else was left to do then, as in Lute. A time
  that has just run out counts as something left, so a script that fails right after `task.wait` exits with status 0.

  Scenario: Others go on while one waits
    Given a file `main.luau` containing:
      """
      local task = require("@std/task")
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
    When I run `neoc main.luau`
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
      local task = require("@std/task")
      task.delay(0.05, print, "closed")
      print("open")
      """
    When I run `neoc main.luau`
    Then it exits with status 0
    And stdout is:
      """
      open
      closed
      """

  Scenario: An error that nothing in a task catches is told, and the others go on
    Given a file `main.luau` containing:
      """
      local task = require("@std/task")
      task.delay(0.05, function()
        error("no pears")
      end)
      task.wait(0.1)
      print("closed")
      """
    When I run `neoc main.luau`
    Then it exits with status 0
    And stdout is "closed"
    And stderr contains "main.luau:3: no pears"

  Scenario: A script can say how long to wait as a duration
    Given a file `main.luau` containing:
      """
      local task = require("@lute/task")
      local duration = require("@lute/time").duration
      task.delay(duration.milliseconds(30), print, "closed", "for today")
      print(task.wait(duration.milliseconds(60)) >= 0.06)
      print(select(2, pcall(task.delay, { seconds = 1 }, print)))
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      closed	for today
      true
      invalid type table passed into task.delay
      """

  Scenario: Others go on while one waits for a program or for input
    Given a file `main.luau` containing:
      """
      local task = require("@lute/task")
      local process = require("@lute/process")
      task.spawn(function()
        print(process.run({ process.execPath(), "child.luau" }).stdout)
      end)
      task.spawn(function()
        pcall(require("@lute/io").read)
        print("read")
      end)
      print("open")
      """
    And a file `child.luau` containing:
      """
      require("@lute/task").wait(0.3)
      print("closed")
      """
    When I run `neoc --allow @lute/io,@lute/process main.luau`
    Then stdout is:
      """
      open
      read
      closed

      """

  Scenario: Tasks go on also after an error of the script itself
    Given a file `main.luau` containing:
      """
      local task = require("@std/task")
      task.delay(0.05, print, "closed")
      error("no pears")
      """
    When I run `neoc main.luau`
    Then it exits with status 0
    And stdout is "closed"
    And stderr contains "main.luau:3: no pears"

  Scenario Outline: The last thing to run decides the status
    Given a file `main.luau` containing:
      """
      local task = require("@std/task")
      <script>
      """
    When I run `neoc main.luau`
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
      local task = require("@std/task")
      local waiting = task.spawn(function()
        print(task.wait(0.05))
        print(coroutine.yield() >= 0.05)
      end)
      coroutine.resume(waiting, "early")
      """
    When I run `neoc main.luau`
    Then it exits with status 0
    And stdout is:
      """
      early
      true
      """

  Scenario: What is cancelled does not go on
    Given a file `main.luau` containing:
      """
      local task = require("@std/task")
      local waiting = task.spawn(function()
        coroutine.finally(coroutine.running(), function(how) print(how) end)
        task.wait(0.05)
        print("never")
      end)
      task.cancel(waiting)
      print("closed")
      """
    When I run `neoc main.luau`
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
    When I run `neoc main.luau`
    Then it exits with status 0
    And stdout is "open"

  Scenario: Waiting is refused where Luau cannot wait
    Given a file `main.luau` containing:
      """
      local task = require("@std/task")
      print(pcall(table.sort, { 2, 1 }, function(a, b)
        task.wait()
        return a < b
      end))
      """
    When I run `neoc main.luau`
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
