Feature: Call Rust in a loop
  As a script author
  I want calls to Rust to be nearly free
  So that I can call it for every item, instead of saving work up into batches

  The limit is a first target. It is for release builds, measured only in performance tests.

  @performance
  Scenario: A million calls
    Given a Rust function `add` that adds two numbers
    And a file `main.luau` containing:
      """
      local total = 0
      for i = 1, 1000000 do
        total = add(total, i)
      end
      print(total)
      """
    When I run the script
    Then it prints "500000500000"
    And it succeeds with a performance target of 50 ms
