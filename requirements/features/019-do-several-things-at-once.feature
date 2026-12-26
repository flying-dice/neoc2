Feature: Do several things at once
  As a script author
  I want to wait for several things together
  So that my script finishes sooner, and still reads like ordinary code

  A task is a Luau coroutine. The functions are those of Lute's `task`. Tasks of one script take turns: one goes on until it waits or ends, and
  nothing interrupts it, so no other task changes a value until it waits, or starts or resumes one itself.

  A wait suspends the coroutine that waits, as in Lute. If a script makes a coroutine of its own and resumes that itself, it gets control back
  as soon as the coroutine waits. Nothing but the end of its wait lets that go on.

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
    Then it exits with status 1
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

  Scenario: An error of the script ends it, whatever its tasks still wait for
    Given a file `main.luau` containing:
      """
      local task = require("@std/task")
      task.delay(60, print, "closed")
      error("no pears")
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stdout is empty
    And stderr contains "main.luau:3: no pears"

  Scenario: Nothing else can resume a coroutine while it waits
    Given a file `main.luau` containing:
      """
      local task = require("@std/task")
      local waiting = task.spawn(function()
        print(task.wait(0.05) >= 0.05)
      end)
      print(select(2, coroutine.resume(waiting)))
      task.spawn(waiting)
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stdout is "cannot resume waiting coroutine"
    And stderr contains "cannot resume thread with status waiting"

  Scenario: What is cancelled does not hold up the end
    Given a file `main.luau` containing:
      """
      local task = require("@std/task")
      local waiting = task.spawn(function()
        coroutine.finally(coroutine.running(), function(how) print(how) end)
        task.wait(60)
      end)
      task.cancel(waiting)
      print("closed")
      """
    When I run `neoc main.luau`
    Then it finishes within 1000 ms
    And stdout is:
      """
      cancelled
      closed
      """

  Scenario: A script that can never go on says so
    Given a file `main.luau` containing:
      """
      coroutine.yield()
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "the script waits for something that never happens"

  Scenario: Waiting is refused where Luau cannot wait
    Given a file `main.luau` containing:
      """
      local task = require("@std/task")
      table.sort({ 2, 1 }, function(a, b)
        task.wait()
        return a < b
      end)
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "cannot wait here"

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
