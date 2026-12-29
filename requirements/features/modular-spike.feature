@next
Feature: Choose the libraries of one runtime
  Scenario: Run without libraries
    Given a project with no installed packages
    Then plain Luau runs and neither "std" nor "@lute/fs" resolves

  Scenario: Install libraries independently
    Given the same executable in every project
    When I install std, lute, both or an unrelated package
    Then only the installed packages resolve
    And native code still requires permission
