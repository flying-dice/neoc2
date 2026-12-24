Feature: Run busy scripts as native code
  As a script author
  I want a script that calculates a lot to run as native code
  So that it is fast without changing it

  The limit is a first target. It is for release builds, on every machine that runs these tests. The interpreter misses it.

  Scenario: Ten million rounds of arithmetic
    Given a file `main.luau` containing:
      """
      local x, sum = 0.5, 0
      for _ = 1, 10000000 do
        x = 3.75 * x * (1 - x)
        sum = sum + x / (1 + x)
      end
      print(sum > 0)
      """
    When I run `neoc main.luau`
    Then stdout is "true"
    And it finishes within 50 ms

  Scenario: An error in native code says where it happened
    Given a file `main.luau` containing:
      """
      local function add(total, item)
        return total + item.price
      end
      local total = 0
      for i = 1, 1000 do
        total = add(total, if i < 1000 then { price = i } else nil)
      end
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "main.luau:2: attempt to index nil with 'price'"
