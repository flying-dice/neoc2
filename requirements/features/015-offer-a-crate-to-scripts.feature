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
      use std::fmt::Display;
      pub fn row(
          a: Option<impl Display>, b: Option<impl Display>, c: Option<impl Display>, d: Option<impl Display>,
          e: Option<impl Display>, f: Option<impl Display>, g: Option<impl Display>, h: Option<impl Display>,
      ) -> String {
          fn cell(of: Option<impl Display>) -> String { of.map_or("-".to_owned(), |of| format!("{of} {}", std::any::type_name_of_val(&of))) }
          [cell(a), cell(b), cell(c), cell(d), cell(e), cell(f), cell(g), cell(h)].join(", ")
      }
      pub fn tidy(text: &str) -> std::borrow::Cow<'_, str> { if text.contains(' ') { text.replace(' ', "").into() } else { text.into() } }
      pub fn tidy_if(text: &str, wanted: bool) -> Option<std::borrow::Cow<'_, str>> { wanted.then(|| tidy(text)) }
      pub fn tidy_bytes(text: &[u8]) -> Result<std::borrow::Cow<'static, [u8]>, ()> { if text.is_empty() { Err(()) } else { Ok(text.to_vec().into()) } }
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
          pub fn put_if_some(&mut self, name: Option<K>, count: V) { name.map(|name| self.0.insert(name, count)); }
          pub fn count(&self, name: &K) -> Option<&V> { self.0.get(name) }
          pub fn count_or_first(&self, name: Option<&K>) -> Option<&V> { name.map_or_else(|| self.0.values().next(), |name| self.0.get(name)) }
          pub fn first(&self) -> Option<(&K, &V)> { self.0.first_key_value() }
          pub fn into_count(self) -> usize { self.0.len() }
          pub fn names(&self) -> Vec<K> where K: Clone { self.0.keys().cloned().collect() }
          pub fn close_with<T>(&self, _: T) {}
          pub fn is_before(&self, one: Option<K>, other: Option<K>) -> bool where Option<K>: Ord { one < other }
          pub fn is_below<W>(&self, one: K, other: &Stock<K, W>) -> bool where W: PartialOrd<K> { other.0.values().any(|other| *other > one) }
      }
      pub trait Parts { type Key: Ord; type Value; }
      impl<K: Ord, V> Parts for Stock<K, V> { type Key = K; type Value = V; }
      impl<K, V> Stock<K, V> where Self: Parts<Key = K, Value = V>, <Self as Parts>::Key: Ord {
          pub fn has(&self, name: &<Self as Parts>::Key) -> bool { self.0.contains_key(name) }
          pub fn keep(&mut self, name: K, count: <Self as Parts>::Value) { self.0.insert(name, count); }
      }
      pub trait Name: Ord {}
      impl<T: Ord> Name for T {}
      impl<K: Name, V> Stock<K, V> { pub fn put_named(&mut self, name: K, count: V) { self.0.insert(name, count); } }
      impl<'a, K, V> IntoIterator for &'a Stock<K, V> {
          type Item = (&'a K, &'a V);
          type IntoIter = std::collections::btree_map::Iter<'a, K, V>;
          fn into_iter(self) -> Self::IntoIter { self.0.iter() }
      }
      pub fn close<T>(_: T) {}
      pub fn close_with_reason<T, R: AsRef<str>>(_: T, reason: R) -> String { reason.as_ref().to_owned() }
      pub fn total<T>(of: Vec<T>) -> usize { of.len() }
      pub fn is_same<T: PartialEq>(one: Vec<T>, other: Vec<T>) -> bool { one == other }
      pub fn contains<T: PartialEq>(one: T, all: Vec<T>) -> bool { all.contains(&one) }
      pub fn holds<T: PartialEq>(all: Vec<T>, one: T) -> bool { all.contains(&one) }
      impl<'a> IntoIterator for &'a Basket {
          type Item = &'a String;
          type IntoIter = std::slice::Iter<'a, String>;
          fn into_iter(self) -> Self::IntoIter { self.0.iter() }
      }
      pub struct Queue<T, P = Option<T>>(Vec<P>, std::marker::PhantomData<T>);
      impl<T> Queue<T> { pub fn new() -> Self { Self(Vec::new(), Default::default()) } }
      impl<T, P: Ord> Queue<T, P> { pub fn is_last(&self, place: P) -> bool { self.0.iter().all(|other| *other < place) } }
      pub fn full_shelf<T>(item: T) -> Vec<T> { let mut shelf = Vec::with_capacity(1); shelf.push(item); shelf }
      pub fn put_if_room<T>(shelf: &mut Vec<T>, item: T) -> bool { let has_room = shelf.len() < shelf.capacity(); if has_room { shelf.push(item) } has_room }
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

  Scenario: Each of eight arguments can be a number, a text or left out
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      print(shop.row())
      print(shop.row(1, "2", nil, 4, "5"))
      print(shop.row("1", 2, "3", 4, "5", 6, "7", "8"))
      """
    Then it prints:
      """
      -, -, -, -, -, -, -, -
      1 f64, 2 &str, -, 4 f64, 5 &str, -, -, -
      1 &str, 2 f64, 3 &str, 4 f64, 5 &str, 6 f64, 7 &str, 8 &str
      """

  Scenario: A script gets a copy of a text that the function may or may not have changed
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      print(shop.tidy("a b"), shop.tidy("ab"))
      print(shop.tidy_if("c d", true), shop.tidy_if("c d", false))
      print(#shop.tidy_bytes("\0\255"))
      """
    Then it prints:
      """
      ab	ab
      cd	nil
      2
      """

  Scenario: A function that fails without an error says so
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local _, problem = pcall(shop.tidy_bytes, "")
      print(problem.code)
      print(problem.message)
      """
    Then it prints:
      """
      error
      it failed, and does not say why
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

  Scenario: A container holds numbers, texts and booleans together, and orders its keys
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local stock = shop.Stock.new()
      local before, replaced = stock:put("pears", 3), stock:put("pears", true)
      print(before, replaced, stock:count("pears"), stock:count("apples"))
      stock:put(5, "five")
      print(stock:first())
      print(stock:count_or_first("pears"), stock:count_or_first(nil))
      stock:keep("nothing", 0 / 0)
      print(stock:count("nothing"))
      """
    Then it prints:
      """
      nil	3	true	nil
      5	five
      true	five
      nan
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
      | change              | function   |
      | stock:put(name, 4)  | put        |
      | stock:into_count()  | into_count |
      | shop.close(stock)   | close      |

  Scenario: A function finds a container as it was
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      print(shop.put_if_room(shop.full_shelf("pears"), "apples"))
      """
    Then it prints:
      """
      false
      """

  Scenario: NaN is an error too where another type stands for the key
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      shop.Queue.new():is_last(0 / 0)
      """
    Then it fails with "main.luau:2:"
    And it fails with "NaN"

  Scenario Outline: NaN as a key and a table as a value are errors
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local all = shop.Stock.new()
      all:<call>
      """
    Then it fails with "main.luau:3:"
    And it fails with "<error>"

    Examples:
      | call                  | error |
      | put(0 / 0, 3)         | NaN   |
      | put_if_some(0 / 0, 3) | NaN   |
      | has(0 / 0)            | NaN   |
      | keep(0 / 0, 3)        | NaN   |
      | count_or_first(0 / 0) | NaN   |
      | put_named(0 / 0, 3)   | NaN   |
      | is_before(1, 0 / 0)   | NaN   |
      | is_below(0 / 0, all)  | NaN   |
      | put("pears", {})      | table |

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

  Scenario: What a function says about other types does not keep it from taking any value
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local stock = shop.Stock.new()
      stock:close_with({})
      stock:close_with(shop.Basket.new())
      print(shop.close_with_reason({}, "sold"))
      print(shop.close_with_reason(shop.Basket.new(), "full"))
      """
    Then it prints:
      """
      sold
      full
      """

  Scenario: Such a function takes a container away from the script
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local mine = shop.Basket.new()
      shop.close_with_reason(mine, "full")
      mine:count()
      """
    Then it fails with "main.luau:4:"
    And it fails with "close_with_reason"

  Scenario: A function that takes a list of anything takes a table of texts or a `Vec`
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local stock = shop.Stock.new()
      stock:put("pears", 3)
      stock:put(5, "five")
      print(shop.total({ "pears", "apples", "plums" }), shop.total(stock:names()))
      """
    Then it prints:
      """
      3	2
      """

  Scenario: Two lists of the same type are both tables of texts, or both a `Vec`
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local stock = shop.Stock.new()
      stock:put(5, "five")
      local is_mixed_taken = pcall(shop.is_same, { "pears" }, stock:names())
      print(shop.is_same({ "pears" }, { "pears" }), shop.is_same(stock:names(), stock:names()), is_mixed_taken)
      """
    Then it prints:
      """
      true	true	false
      """

  Scenario: The place of a `Vec` among the arguments does not matter
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local stock = shop.Stock.new()
      stock:put(5, "five")
      print(shop.contains("pears", { "pears" }), shop.contains(5, stock:names()), shop.contains(6, stock:names()))
      print(shop.holds({ "pears" }, "pears"), shop.holds(stock:names(), 5), shop.holds(stock:names(), 6))
      """
    Then it prints:
      """
      true	true	false
      true	true	false
      """

  Scenario: A `Vec` that such a function has taken is gone
    When the package runs a script `main.luau` containing:
      """
      local shop = require("@rust/shop")
      local names = shop.Stock.new():names()
      shop.total(names)
      shop.total(names)
      """
    Then it fails with "main.luau:4:"
    And it fails with "'total' took it"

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
      Basket Coin Queue Stock close close_with_reason contains full_shelf holds is_open is_same label put_if_room row sales total	nil
      """
