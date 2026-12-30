Feature: Run a module in another VM
  As a script author
  I want to run a module of mine in a VM of its own
  So that my scripts can use more than one core

  A package brings the function for it, as any other [function of neoc](021-use-a-native-module.feature): here the example `nursery`.
  `create_vm(path)` loads the module at `path`, as `require` would, but in a new VM on a thread of its own. The
  script waits for that. It gets a table with a function for each one that the module returns under a text. To call one runs it in the other VM. The
  coroutine that calls it waits for the results, and others go on.

  Arguments and results are copied: `nil`, booleans, numbers, vectors, texts, buffers and tables. Metatables stay behind, and a copy is never frozen.
  Anything else is an error, such as a function, or a table that contains itself. So is a copy of more than 1 GiB, where a value counts each time that it occurs.

  A call returns only its results, and an error in a call is one for its caller. If the last argument or result is `nil`, some are lost: as many
  arrive as Luau says that a table of them has. So `1, nil` arrives as `1`, and `1, nil, nil, 4, nil` too.

  Once nothing can call the other VM any more, it ends as a script does: when nothing that it has started is left to do. Nothing can call it when Luau has collected
  the functions, or when the script has ended. neoc waits for all of them before it exits by itself, so a loop without an end in one keeps neoc running.
  An error that nothing in it catches is told at once, and does not change the status of the script.

  neoc sets no limit to how many VMs there are. A program that hosts the VM and limits its scripts cannot offer this to them.

  Background:
    Given the folder `nursery` has the example `nursery` as a package
    And a file `shop.luau` containing:
      """
      local task = require("./nursery")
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
      local vm = require("./nursery")
      local shop, other = vm.create_vm("./shop"), vm.create_vm("./shop")
      print(shop.price("pears", 2))
      shop.sell()
      print(shop.sell(), other.sell(), shop.name)
      """
    When I run `neoc --allow nursery main.luau`
    Then stdout is:
      """
      pears	6
      2	1	nil
      """

  Scenario: Values of Rust stay in their VM
    Given a file `kitchen.luau` containing:
      """
      local Duration = require("@rust/std").time.Duration
      return {
        bake = function(seconds) return Duration.from_secs(seconds):as_millis() end,
        time_left = function() return Duration.from_secs(300) end,
        take = function() end,
      }
      """
    And a file `main.luau` containing:
      """
      local kitchen = require("./nursery").create_vm("./kitchen")
      print(kitchen.bake(2) == 2000)
      print(pcall(kitchen.time_left))
      print(pcall(kitchen.take, require("@rust/std").time.Duration.from_secs(1)))
      """
    When I run `neoc --allow nursery,@rust/std/time main.luau`
    Then stdout is:
      """
      true
      false	Failed to copy arguments between VMs
      false	Failed to copy arguments between VMs
      """

  Scenario: An error in a call is one for its caller
    Given a file `main.luau` containing:
      """
      local shop = require("./nursery").create_vm("./shop")
      print(pcall(shop.fail))
      print(pcall(shop.price, print))
      print(shop.sell())
      """
    When I run `neoc --allow nursery main.luau`
    Then stdout is:
      """
      false	./shop.luau:7: no pears
      false	Failed to copy arguments between VMs
      1
      """

  Scenario Outline: What the other VM has started goes on to its end
    Given a file `main.luau` containing:
      """
      local shop = require("./nursery").create_vm("./shop")
      print("open")
      shop.close()
      <end>
      """
    When I run `neoc --allow nursery main.luau`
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
      local task = require("./nursery")
      return { fail = function() task.delay(0.1, function() error("no pears") end) end }
      """
    And a file `main.luau` containing:
      """
      require("./nursery").create_vm("./later").fail()
      print("open")
      """
    When I run `neoc --allow nursery main.luau`
    Then it exits with status 0
    And stdout is "open"
    And stderr contains "later.luau:2: no pears"

  Scenario: A module that does not load is an error of `create_vm`
    Given a file `broken.luau` containing:
      """
      error("sold out")
      """
    And a file `main.luau` containing:
      """
      require("./nursery").create_vm("./broken")
      """
    When I run `neoc --allow nursery main.luau`
    Then it exits with status 1
    And stderr contains "./main.luau:1: Failed to spawn, target module error: ./broken.luau:1: sold out"

  Rule: The other VM may do what the script may

    Background:
      Given a file `helper.luau` containing:
        """
        local process = require("@rust/std").process
        return { exit = function(status) process.exit(status) end }
        """
      And a file `main.luau` containing:
        """
        local helper = require("./nursery").create_vm("./helper")
        print("open")
        helper.exit(3)
        """

    Scenario: What I allow the script, I allow there too
      When I run `neoc --allow nursery,@rust/std/process main.luau`
      Then it exits with status 3
      And stdout is "open"

    Scenario: It gets nothing else
      When I run `neoc --allow nursery main.luau`
      Then it exits with status 1
      And stderr contains "helper.luau:1: permission denied for module `@rust/std/process`"
