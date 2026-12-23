@next
Feature: Stop in time
  As a script author
  I want a script to stop when going on makes no sense
  So that a mistake does not take my machine down

  Scenario: Nobody reads the output any more
    Given a file `main.luau` containing:
      """
      while true do print("more") end
      """
    When I run `neoc main.luau` and close its output after the first line
    Then it ends within a second
    And stderr is empty
    # The owner has yet to decide its exit status.

  Scenario: The memory is used up
    Given a file `main.luau` containing:
      """
      local all = {}
      while true do table.insert(all, string.rep("x", 1000000) .. #all) end
      """
    And the operating system refuses a program more than 100 MB
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "not enough memory"
