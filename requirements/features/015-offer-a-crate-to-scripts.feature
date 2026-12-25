@module-bindgen
Feature: Offer a crate to scripts
  As a Rust developer
  I want to offer all of a crate to scripts without writing the connection myself
  So that a script can use it with `require`, as it uses Rust's standard library

  The bindings are a file of Rust source, printed from the plan that the report and the types come from. The developer
  puts it into their package, and passes its `MODULE` to `luau-vm`.

  Background:
    Given a Rust crate `shop` containing:
      """
      pub fn label(value: impl ToString) -> String { format!("{} {}", std::any::type_name_of_val(&value), value.to_string()) }
      pub fn is_open() -> bool { true }
      pub unsafe fn peek() {}
      pub mod sales {
          pub fn count() -> u64 { u64::MAX }
          pub fn end(text: &str) -> Result<f64, std::num::ParseFloatError> { text.parse() }
      }
      pub mod staff { pub struct Clerk; }
      #[derive(Clone, Copy)]
      pub struct Coin(u32);
      impl Coin {
          pub fn of(cents: u32) -> Self { Self(cents) }
          pub fn cents(self) -> u32 { self.0 }
      }
      pub struct Basket(Vec<String>);
      impl Basket {
          pub fn new() -> Self { Self(Vec::new()) }
          pub fn put(&mut self, fruit: &str) { self.0.push(fruit.to_owned()) }
          pub fn count(&self) -> usize { self.0.len() }
          pub fn first(&self) -> Option<String> { self.0.first().cloned() }
          pub fn split(self) -> (Self, Self) { let mut one = self.0; let other = one.split_off(one.len() / 2); (Self(one), Self(other)) }
          pub fn sell(self) -> Result<Coin, std::fmt::Error> { Ok(Coin(self.0.len() as u32 * 10)) }
      }
      pub struct Stock<K, V>(std::collections::BTreeMap<K, V>);
      impl<K: Ord, V> Stock<K, V> {
          pub fn new() -> Self { Self(Default::default()) }
          pub fn put(&mut self, name: K, count: V) -> Option<V> { self.0.insert(name, count) }
          pub fn count(&self, name: &K) -> Option<&V> { self.0.get(name) }
          pub fn first(&self) -> Option<(&K, &V)> { self.0.first_key_value() }
      }
      impl<'a, K, V> IntoIterator for &'a Stock<K, V> {
          type Item = (&'a K, &'a V);
          type IntoIter = std::collections::btree_map::Iter<'a, K, V>;
          fn into_iter(self) -> Self::IntoIter { self.0.iter() }
      }
      impl<'a> IntoIterator for &'a Basket {
          type Item = &'a String;
          type IntoIter = std::slice::Iter<'a, String>;
          fn into_iter(self) -> Self::IntoIter { self.0.iter() }
      }
      pub fn close<T>(_: T) {}
      """
    And a package that uses `shop` and `luau-vm`
    And the package has the bindings of `shop`, and offers them to scripts

  Scenario: A script calls its functions
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      print(shop.sales.count())
      print(shop.sales["end"]("2.5"))
      """
    Then it prints:
      """
      18446744073709551615
      2.5
      """

  Scenario: An error of its functions names the line of the script
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      print(shop.sales["end"]("pears"))
      """
    Then it fails with "main.luau:2: invalid float literal"

  Scenario: A value that a function gives has methods
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local mine = shop.Basket.new()
      mine:put("pear")
      shop.Basket.put(mine, "apple")
      print(mine:count())
      """
    Then it prints:
      """
      2
      """

  Scenario: What Rust may not have is `nil`, and a pair is two results
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local mine = shop.Basket.new()
      print(mine:first())
      mine:put("pear")
      mine:put("apple")
      local one, other = mine:split()
      print(one:first(), other:first())
      """
    Then it prints:
      """
      nil
      pear	apple
      """

  Scenario: A value that Rust copies stays with the script
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local coin = shop.Coin.of(20)
      print(coin:cents() + coin:cents())
      """
    Then it prints:
      """
      40
      """

  Scenario: A function that takes a value leaves the script nothing of it
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local mine = shop.Basket.new()
      mine:sell()
      mine:count()
      """
    Then it fails with "main.luau:4:"
    And it fails with "sell"

  Scenario: A container holds whatever the script puts in, in one order
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local stock = shop.Stock.new()
      print(stock:put("pears", 3), stock:put("pears", true), stock:count("pears"), stock:count("apples"))
      stock:put(5, "five")
      print(stock:first())
      """
    Then it prints:
      """
      nil	3	true	nil
      5	five
      """

  Scenario: A script loops over a value as Rust does over a reference to it
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local stock = shop.Stock.new()
      stock:put("pears", 3)
      stock:put("apples", 5)
      for name, count in stock do print(name, count, stock:count(name)) end
      local basket = shop.Basket.new()
      basket:put("plum")
      for fruit in basket do print(fruit) end
      """
    Then it prints:
      """
      apples	5	5
      pears	3	3
      plum
      """

  Scenario Outline: To change or give away a value ends the loops over it
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local stock = shop.Stock.new()
      stock:put("pears", 3)
      for name in stock do
        <change>
      end
      """
    Then it fails with "main.luau:4:"
    And it fails with "'<function>' ended this loop"

    Examples:
      | change              | function |
      | stock:put(name, 4)  | put      |
      | shop.close(stock)   | close    |

  Scenario Outline: What a container cannot hold is an error
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      shop.Stock.new():put(<name>, <count>)
      """
    Then it fails with "main.luau:2:"
    And it fails with "<error>"

    Examples:
      | name    | count | error |
      | 0 / 0   | 3     | NaN   |
      | "pears" | {}    | table |

  Scenario: A function that only takes a value takes any
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      shop.close({})
      local stock = shop.Stock.new()
      shop.close(stock)
      stock:first()
      """
    Then it fails with "main.luau:5:"
    And it fails with "close"

  Scenario: If Rust lets the caller choose a type, the script does so with what it passes
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      print(shop.label(3))
      print(shop.label("3"))
      """
    Then it prints:
      """
      f64 3
      &str 3
      """

  Scenario Outline: A name that scripts do not get says why
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      print(shop.<name>)
      """
    Then it fails with "main.luau:2: <name> is not available: <reason>"

    Examples:
      | name    | reason                        |
      | peek    | it is unsafe                  |
      | staff   | scripts can use nothing in it |

  Scenario: A loop only finds what scripts get, and other names are `nil`
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local names = {}
      for name in shop do table.insert(names, name) end
      table.sort(names)
      print(table.concat(names, " "), shop.pears)
      """
    Then it prints:
      """
      Basket Coin Stock close is_open label sales	nil
      """
