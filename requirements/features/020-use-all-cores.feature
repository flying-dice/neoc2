Feature: Use all cores
  As a script author
  I want to spread heavy work over all cores
  So that it finishes sooner

  A worker is a module that runs on a thread of its own, in a VM of its own. The script calls its functions like any others, and waits for them
  like for anything else, so other tasks go on. As in Lute, `vm.create(path)` starts one, and holds up the script until the module is loaded, as `require` does.

  As in Lute, a call returns its arguments and then the results.

  Each worker has its own values, and none of them are those of the script. Arguments and results are copied: `nil`, booleans, numbers, `u64`, `i64`, texts, and tables of these.

  A script and all of its workers, those that its workers start included, have limits together: how many workers there can be at once, and how much
  memory the copies can have that are on their way. `neoc` allows 256 workers and 1 GiB. A program that hosts the VM sets its own, apart from the limits
  that each VM has for time and memory.

  A worker ends with the script. Only one that is in a function of Rust cannot be stopped before that returns. The script waits 5 seconds for it, and then ends
  without it, but the worker counts until its thread has ended. The host can ask how many are left, and wait for them.

  Scenario: A worker calculates while the script goes on
    Given a file `main.luau` containing:
      """
      local task = require("@std/task")
      local vm = require("@lute/vm")
      local harvest = vm.create("./harvest")
      task.spawn(harvest.forever)
      for _ = 1, 3 do
        task.wait(0.02)
        print("open")
      end
      error("closed")
      """
    And a file `harvest.luau` containing:
      """
      return { forever = function() while true do end end }
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stdout is:
      """
      open
      open
      open
      """
    And stderr contains "main.luau:9: closed"

  Scenario: Several workers share the work
    Given a file `main.luau` containing:
      """
      local task = require("@std/task")
      local vm = require("@lute/vm")
      local total, left, main = 0, 4, coroutine.running()
      for part = 1, 4 do
        task.spawn(function()
          local sum = vm.create("./sum")
          local _, sum_of_part = sum.between({ first = part * 100 - 99, last = part * 100 })
          total += sum_of_part
          left -= 1
          if left == 0 then task.defer(main) end
        end)
      end
      coroutine.yield()
      print(total)
      """
    And a file `sum.luau` containing:
      """
      local function between(range)
        local sum = 0
        for number = range.first, range.last do sum += number end
        return sum
      end
      return { between = between }
      """
    When I run `neoc main.luau`
    Then stdout is "80200"

  Scenario: An error in a worker is an ordinary error
    Given a file `main.luau` containing:
      """
      local vm = require("@lute/vm")
      local shop = vm.create("./shop")
      print(pcall(shop.sell, "figs"))
      """
    And a file `shop.luau` containing:
      """
      return { sell = function(what) error("no " .. what) end }
      """
    When I run `neoc main.luau`
    Then it prints a line containing "shop.luau:1: no figs"

  Scenario: A function cannot go to a worker
    Given a file `main.luau` containing:
      """
      local vm = require("@lute/vm")
      vm.create("./shop").sell(print)
      """
    And a file `shop.luau` containing:
      """
      return { sell = function() end }
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "main.luau:2: Failed to copy arguments between VMs: a function"

  Scenario: A call returns its arguments and then the results
    Given a file `main.luau` containing:
      """
      local vm = require("@lute/vm")
      local basket = { "figs" }
      local same, count = vm.create("./shop").add(basket)
      print(same == basket, #basket, count)
      """
    And a file `shop.luau` containing:
      """
      local function add(basket)
        table.insert(basket, "pears")
        return #basket
      end
      return { add = add }
      """
    When I run `neoc main.luau`
    Then stdout is "true	1	2"

  Scenario: An error that a worker does not catch is told, and the script goes on
    Given a file `main.luau` containing:
      """
      local vm = require("@lute/vm")
      vm.create("./shop").open()
      print("closed")
      """
    And a file `shop.luau` containing:
      """
      local task = require("@std/task")
      return { open = function() task.spawn(error, "no pears") end }
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stdout is "closed"
    And stderr contains "no pears"

  Scenario: Workers print whole lines
    Given a file `main.luau` containing:
      """
      local task = require("@std/task")
      local vm = require("@lute/vm")
      for _ = 1, 2 do task.spawn(vm.create("./shop").open) end
      """
    And a file `shop.luau` containing:
      """
      local function open()
        for _ = 1, 2000 do print("pears", "apples", "plums") end
      end
      return { open = open }
      """
    When I run `neoc main.luau`
    Then it exits with status 0
    And stdout is 4000 lines of "pears	apples	plums"

  Scenario: A script has so many workers at once
    Given a file `main.luau` containing:
      """
      local vm = require("@lute/vm")
      local shops = {}
      for i = 1, 256 do shops[i] = vm.create("./shop") end
      print(#shops)
      vm.create("./shop")
      """
    And a file `shop.luau` containing:
      """
      return { open = function() end }
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stdout is "256"
    And stderr contains "main.luau:5: a script and its workers can have 256 workers at once"
