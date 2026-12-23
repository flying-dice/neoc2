@module-bindgen
Feature: See what scripts get of a crate
  As a Rust developer
  I want a report of what scripts get of a crate, and why not the rest
  So that I know what to change in the crate, and what to wait for

  Background:
    Given a Rust crate `shop` containing:
      """
      pub fn shout(text: &str) -> String { text.to_uppercase() }
      pub unsafe fn peek(_address: usize) -> u8 { 0 }
      pub fn is_open() -> bool { true }
      pub fn price(_name: &str) -> Result<u32, UnknownName> { Err(UnknownName) }
      #[derive(Debug)]
      pub struct UnknownName;
      impl std::error::Error for UnknownName {}
      impl std::fmt::Display for UnknownName {
          fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("unknown") }
      }
      pub fn order(_name: &str) -> Result<u32, SoldOut> { Err(SoldOut) }
      pub struct SoldOut;
      pub fn end() {}
      #[cfg(target_os = "none")]
      pub fn only_elsewhere() {}
      """

  Scenario Outline: Every public item has an answer
    When I ask for the report of `shop`
    Then the report has the line "<answer>"

    Examples:
      | answer                                                                                                   |
      | - function `shop::shout`: offered as `(&str) -> String`                                                  |
      | - function `shop::price`: offered as `(&str) -> u32, or the error 'unknown_name'`                        |
      | - function `shop::peek`: not available: it is unsafe                                                     |
      | - function `shop::is_open`: not available yet: it uses a `bool`                                          |
      | - struct `shop::UnknownName`: not available yet: it is or uses a Rust object                             |
      | - function `shop::order`: not available yet: it fails with a type that does not always implement `Error` |
      | - function `shop::end`: offered as `() -> ()`, which a script writes as `["end"]`                        |

  Scenario: What rustdoc did not see is not in the report
    When I ask for the report of `shop`
    Then the report does not mention `only_elsewhere`

  Scenario: The report says how much is missing
    When I ask for the report of `shop`
    Then the report has the line "| function | 3 | 2 | 1 |"
    And the report has the line "| it uses a `bool` | 1 | 1 |"

  Scenario: The report says what rustdoc leaves out
    When I ask for the report of `shop`
    Then the report has the line "Not listed, because rustdoc does not tell about it: what is `#[doc(hidden)]`, methods in `impl dyn Trait`, and what a crate adds to slices, arrays, references and raw pointers of another one."

  @next
  Scenario: A type that only an alias leads to is listed with what is inside
    Given a Rust crate `clocks` containing:
      """
      mod private {
          pub struct Clock;
          impl Clock { pub fn now() -> u64 { 0 } }
      }
      pub type Clock = private::Clock;
      """
    When I ask for the report of `clocks`
    Then the report has the line "- function `clocks::Clock::now`: offered as `() -> u64`"

  Scenario: A damaged file is refused
    Given rustdoc's file for `shop` has lost the description of `shout`
    When I ask for the report of `shop`
    Then it fails with "it names an item that it does not describe"

  Scenario: Files of another Rust version are refused
    Given rustdoc's file for `shop` has format version 1
    When I ask for the report of `shop`
    Then it fails with "expected, got 1"
