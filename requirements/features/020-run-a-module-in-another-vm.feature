Feature: Run a module in another VM
  As a Lute user
  I want `vm.create` to do in neoc what it does in Lute
  So that my scripts can use more than one core

  `@lute/vm` has one function, as in Lute. `vm.create(path)` loads the module at `path`, as `require` would, but in a new VM on a thread of its own. The
  script waits for that. It gets a table with a function for each one that the module returns under a text. To call one runs it in the other VM. The
  coroutine that calls it waits for the results, and others go on.

  Arguments and results are copied: `nil`, booleans, numbers, vectors, texts, buffers and tables. Metatables stay behind, and a copy is never frozen.
  Anything else is an error, such as a function, or a table that contains itself. So is a copy of more than 1 GiB, where a value counts each time that it occurs.

  This follows Lute's main branch where that has corrected version 1.0.0: a call returns only its results, not its arguments too, and an error in a call is one for
  its caller. If the last argument or result is `nil`, some are lost, as in both: as many arrive as Luau says that a table of them has. So
  `1, nil` arrives as `1`, and `1, nil, nil, 4, nil` too.

  Once nothing can call the other VM any more, it ends as a script does: when nothing that it has started is left to do. Nothing can call it when Luau has collected
  the functions, or when the script has ended. neoc waits for all of them before it exits, so a loop without an end in one keeps neoc running, as in Lute.
  An error that nothing in it catches is told at once, or once its files are closed if it is the last thing that happens there, and does not change the status of the script.

  neoc sets no limit to how many VMs there are. A program that hosts the VM and limits its scripts cannot offer this to them.

  Background:
    Given a file `shop.luau` containing:
      """
      local task = require("@lute/task")
      local sold = 0
      return {
        name = "shop",
        price = function(fruit, count) return fruit, count * 3 end,
        sell = function() sold += 1 return sold end,
        fail = function() error("no pears") end,
        close = function() task.delay(0.1, print, "closed") end,
      }
      """

  Scenario: A script calls a module in another VM
    Given a file `main.luau` containing:
      """
      local vm = require("@lute/vm")
      local shop, other = vm.create("./shop"), vm.create("./shop")
      print(shop.price("pears", 2))
      shop.sell()
      print(shop.sell(), other.sell(), shop.name)
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      pears	6
      2	1	nil
      """

  Scenario: Durations, instants and hash functions stay in their VM, as in Lute
    Given a file `kitchen.luau` containing:
      """
      local duration = require("@lute/time").duration
      return {
        bake = function(minutes) return duration.minutes(minutes):toSeconds() end,
        time_left = function() return duration.minutes(5) end,
        take = function() end,
      }
      """
    And a file `main.luau` containing:
      """
      local time = require("@lute/time")
      local kitchen = require("@lute/vm").create("./kitchen")
      print(kitchen.bake(2))
      print(pcall(kitchen.time_left))
      for _, value in { time.duration.minutes(5), time.now(), require("@lute/crypto").hash.md5 } :: { any } do
        print(pcall(kitchen.take, value))
      end
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      120
      false	Failed to copy arguments between VMs
      false	Failed to copy arguments between VMs
      false	Failed to copy arguments between VMs
      false	Failed to copy arguments between VMs
      """

  Scenario: An error in a call is one for its caller
    Given a file `main.luau` containing:
      """
      local shop = require("@lute/vm").create("./shop")
      print(pcall(shop.fail))
      print(pcall(shop.price, print))
      print(shop.sell())
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      false	shop.luau:7: no pears
      false	Failed to copy arguments between VMs
      1
      """

  Scenario Outline: What the other VM has started goes on to its end
    Given a file `main.luau` containing:
      """
      local shop = require("@lute/vm").create("./shop")
      print("open")
      shop.close()
      <end>
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      open
      closed
      """
    And it exits with status <status>

    Examples:
      | end               | status |
      |                   | 0      |
      | error("no pears") | 1      |

  Scenario: An error that nothing in the other VM catches is told
    Given a file `later.luau` containing:
      """
      local task = require("@lute/task")
      return { fail = function() task.delay(0.1, function() error("no pears") end) end }
      """
    And a file `main.luau` containing:
      """
      require("@lute/vm").create("./later").fail()
      print("open")
      """
    When I run `neoc main.luau`
    Then it exits with status 0
    And stdout is "open"
    And stderr contains "later.luau:2: no pears"

  Scenario: A module that does not load is an error of `create`
    Given a file `broken.luau` containing:
      """
      error("sold out")
      """
    And a file `main.luau` containing:
      """
      require("@lute/vm").create("./broken")
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "main.luau:1: Failed to spawn, target module error: broken.luau:1: sold out"

  Rule: The other VM may do what the script may

    Background:
      Given a file `helper.luau` containing:
        """
        local process = require("@lute/process")
        return { exit = process.exit }
        """
      And a file `main.luau` containing:
        """
        local helper = require("@lute/vm").create("./helper")
        print("open")
        helper.exit(3)
        """

    Scenario: What I allow the script, I allow there too
      When I run `neoc --allow @lute/process main.luau`
      Then it exits with status 3
      And stdout is "open"

    Scenario: It gets nothing else
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "helper.luau:1: permission denied for module `@lute/process`"
