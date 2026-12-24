Feature: Run scripts as native code
  As a script author
  I want a script that calculates a lot to run as native code
  So that it is fast without changing it

  neoc compiles every script to native code before it runs. Where Luau cannot make native code, its interpreter runs the script.

  Luau can make native code on ARM64, and on x86-64 with AVX. A scenario with `@native` is only for these machines.

  The limits are first targets. They are for release builds. The interpreter misses the first one, and native code the second.

  @native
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

  Scenario: A large script is done soon without native code
    Given a file `main.luau` with 8000 functions one after another
    When I run `neoc --no-native main.luau`
    Then it exits with status 0
    And it finishes within 150 ms
