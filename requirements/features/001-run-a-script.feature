Feature: Run a script
  As a script author
  I want to run a Luau script from the command line
  So that I see what it prints, or why it failed

  Scenario: A script prints
    Given a file `main.luau` containing:
      """
      print("hello")
      """
    When I run `neoc main.luau`
    Then it exits with status 0
    And stdout is "hello"

  Scenario: A failing script says what went wrong, and where
    Given a file `main.luau` containing:
      """
      local function read(...)
        error("no data")
      end
      read()
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains:
      """
      ./main.luau:2: no data
      stacktrace:
      [C] function error
      ./main.luau:2 function read
      ./main.luau:4
      """

  Scenario: A short function runs where it is called, so an error does not show it, as in Lute
    Given a file `main.luau` containing:
      """
      local function read()
        error("no data")
      end
      read()
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains:
      """
      ./main.luau:2: no data
      stacktrace:
      [C] function error
      ./main.luau:2

      """

  Scenario: Only the lines are shown of an error that is a table, as in Lute
    Given a file `main.luau` containing:
      """
      local problem = setmetatable({ code = 7 }, { __tostring = function() return "out of stock" end })
      print(select(2, pcall(error, problem)))
      error(problem)
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stdout is "out of stock"
    And stderr contains:
      """
      stacktrace:
      [C] function error
      ./main.luau:3
      """

  Scenario: A script that is not valid Luau does not run
    Given a file `main.luau` containing:
      """
      print("started")
      local = 1
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stdout is empty
    And stderr contains "main.luau:2:"

  Scenario: Endless recursion is an error, not a crash
    Given a file `main.luau` containing:
      """
      local function again() return 1 + again() end
      again()
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "stack overflow"

  Scenario: Source nested too deeply is an error, not a crash
    Given a file `main.luau` with 2000 functions inside each other
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "main.luau:1:"

  Scenario: What a script leaves for its end still runs
    Given a file `main.luau` containing:
      """
      coroutine.finally(coroutine.running(), function() print("closed") end)
      print("open")
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      open
      closed
      """
