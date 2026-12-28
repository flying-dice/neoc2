Feature: Start at once
  As a script author
  I want my script to run the moment I start it
  So that I can use neoc for the smallest jobs

  The limit is a first target. It is for release builds, measured only in performance tests.

  @performance
  Scenario: A small script is done before I notice
    Given a file `main.luau` containing:
      """
      print("hello")
      """
    When I run `neoc main.luau`
    Then stdout is "hello"
    And it succeeds with a performance target of 10 ms
