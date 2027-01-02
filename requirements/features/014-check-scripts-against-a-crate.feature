@module-bindgen
Feature: Check scripts against a crate
  As a script author
  I want the Luau types of a Rust crate
  So that my editor and Luau's type checker find my mistakes before the script runs

  The types are a file of Luau, printed from the plan that the report comes from. Until the package manager puts it into
  a project, an alias in `.luaurc` leads to it.

  Rule: The types say what scripts get

    Background:
      Given a Rust crate `shop` containing:
        """
        //! What a shop needs.

        /// Says what something costs.
        ///
        /// The price is in cents:
        ///
        /// ```
        /// assert_eq!(shop::price("pear", 2), 80);
        /// ```
        pub fn price(name: &str, count: u32) -> u32 { count * 10 * name.len() as u32 }

        /// All that was ever sold.
        pub mod sales {
            /// Counts them.
            pub fn count() -> u64 { 3 }
            pub fn undo(_count: u64) -> Result<(), std::fmt::Error> { Ok(()) }
            pub fn end() {}
        }

        /// Says what it was.
        #[deprecated(since = "1.2.0", note = "use `price`")]
        pub fn old_price() -> u32 { 1 }
        #[deprecated]
        pub fn older_price() -> u32 { 1 }

        pub fn label(value: impl ToString) -> String { value.to_string() }
        pub fn is_open() -> bool { true }
        pub fn initial() -> char { 'p' }

        pub fn swap(bytes: &[u8]) -> Vec<u8> { bytes.iter().rev().copied().collect() }
        pub fn names() -> Vec<String> { Vec::new() }
        pub fn pick(names: Vec<&str>, limit: Option<u64>) {}

        #[derive(Debug)]
        pub struct NoPears;
        """
      When I ask for the Luau types of `shop`

    Scenario: They have the documentation of the crate, with its examples as they are
      Then the types have the lines:
        """
        --- Says what something costs.
        ---
        --- The price is in cents:
        ---
        --- ```
        --- assert_eq!(shop::price("pear", 2), 80);
        --- ```
        price: (name: string, count: number) -> number,
        """
      And the types have the lines:
        """
        --- Says what it was.
        ---
        --- **Deprecated**: use `price`
        old_price: () -> number,
        """
      And the types have the lines:
        """
        --- **Deprecated**
        older_price: () -> number,
        """
      And the types have the lines:
        """
        --- What a shop needs.
        return (nil :: any) :: {
        """

    Scenario: What is inside a module is inside its table
      Then the types have the lines:
        """
        --- All that was ever sold.
        sales: {
            --- Counts them.
            count: () -> u64,
            ["end"]: () -> (),
            --- If it fails, the `code` of the error is `error`.
            undo: (_count: number | u64) -> (),
        },
        """

    Scenario: A function with a choice of types has a signature for each
      Then the types have the line "label: ((value: number) -> string) & ((value: string) -> string),"

    Scenario Outline: Yes or no, bytes, lists of texts and what can be nil have a type too
      Then the types have the line "<line>"

      Examples:
        | line                                                     |
        | is_open: () -> boolean,                                  |
        | swap: (bytes: string) -> string,                         |
        | names: () -> {string},                                   |
        | pick: (names: {string}, limit: (number \| u64)?) -> (),  |

    Scenario: What scripts cannot have is not in the types
      Then the types do not mention "initial"
      And the types do not mention "NoPears"

  Rule: Luau's checker finds mistakes in strict mode

    Background:
      Given a Rust crate `shop` containing:
        """
        pub fn price(name: &str) -> u32 { name.len() as u32 }
        pub fn sold() -> u64 { 3 }
        pub fn owed() -> i64 { -3 }
        pub fn refund(_count: u64) {}
        pub fn label(value: impl ToString) -> String { value.to_string() }
        pub fn is_open() -> bool { true }
        pub fn initial() -> char { 'p' }
        """
      And the Luau types of `shop` are in my project

    Scenario: A correct script is accepted
      Given a file `main.luau` containing:
        """
        --!strict
        local shop = require("@rust/shop")
        local total: number = shop.price("pear") + 1
        local label: string = shop.label(total) .. shop.label("pear")
        local sold = shop.sold()
        local open: boolean = shop.is_open()
        shop.refund(sold)
        shop.refund(2)
        print(label, open, sold + 1, 2 * sold, -shop.owed(), sold < sold, sold:tonumber() + total, `{sold} pears`)
        print(sold .. shop.owed(), (typeof(sold) :: string) == "u64")
        """
      When I check `main.luau` with Luau's type checker
      Then it finds nothing

    Scenario Outline: A mistake is reported with its line
      Given a file `main.luau` containing:
        """
        --!strict
        local shop = require("@rust/shop")
        <mistake>
        """
      When I check `main.luau` with Luau's type checker
      Then it reports line 3, and no other

      Examples: A wrong argument
        | mistake                 |
        | shop.price(5)           |
        | shop.price()            |
        | shop.price("pear", 2)   |
        | shop.label({})          |
        | shop.refund(shop.owed()) |

      Examples: A wrong use of a result
        | mistake                              |
        | print(shop.price("pear"):upper())    |
        | print(shop.sold() == 3)              |
        | print(shop.sold() < 3)               |
        | print(shop.sold() + shop.owed())     |

      Examples: A name that does not exist, or is not available
        | mistake        |
        | shop.weigh()   |
        | shop.initial() |

  Rule: A value that scripts hold has a type of its own, with its methods

    Background:
      Given a Rust crate `shop` containing:
        """
        pub struct Basket(Vec<String>);
        impl Basket {
            /// An empty one.
            pub fn new() -> Self { Self(Vec::new()) }
            pub fn put(&mut self, fruit: &str) { self.0.push(fruit.to_owned()) }
            pub fn count(&self) -> usize { self.0.len() }
            pub fn first(&self) -> Option<String> { self.0.first().cloned() }
            pub fn sizes(&self) -> (usize, usize) { (self.0.len(), self.0.capacity()) }
            pub fn pour(&mut self, other: Self) { self.0.extend(other.0) }
        }
        pub struct Till(());
        impl Till { pub fn new() -> Self { Self(()) } }
        pub fn age(_: &Basket) -> std::time::Duration { std::time::Duration::ZERO }
        pub fn wait(_: std::time::Duration) {}
        """
      And the Luau types of `shop` are in my project

    Scenario: A correct script is accepted, and can name the type
      Given a file `main.luau` containing:
        """
        --!strict
        local shop = require("@rust/shop")
        local function fill(basket: shop.Basket)
          basket:put("pear")
        end
        local mine = shop.Basket.new()
        fill(mine)
        mine:pour(shop.Basket.new())
        local count: number = mine:count() + shop.Basket.count(mine)
        shop.wait(shop.age(mine))
        local first = mine:first()
        if first then print(first:upper()) end
        local used, capacity = mine:sizes()
        print(count, mine, capacity - used)
        """
      When I check `main.luau` with Luau's type checker
      Then it finds nothing

    Scenario Outline: A mistake is reported with its line
      Given a file `main.luau` containing:
        """
        --!strict
        local shop = require("@rust/shop")
        local mine = shop.Basket.new()
        <mistake>
        """
      When I check `main.luau` with Luau's type checker
      Then it reports line 4, and no other

      Examples:
        | mistake                    |
        | mine:push("pear")          |
        | mine:put(5)                |
        | mine:count():upper()       |
        | mine:first():upper()       |
        | mine:sizes():upper()       |
        | mine:pour(shop.Till.new()) |
        | mine:pour({})              |
        | mine:pour(shop.age(mine))  |
        | print(mine["@type"])       |

  Rule: The types know what is in a container

    Background:
      Given a Rust crate `shop` containing:
        """
        use std::{borrow::Borrow, collections::BTreeMap};
        pub struct Stock<K, V>(BTreeMap<K, V>);
        impl<Name: Ord, Count> Stock<Name, Count> {
            /// An empty one.
            pub fn new() -> Self { Self(BTreeMap::new()) }
            /// Gives what was there before.
            pub fn put(&mut self, name: Name, count: Count) -> Option<Count> { self.0.insert(name, count) }
            pub fn count<Q: Ord + ?Sized>(&self, name: &Q) -> Option<&Count> where Name: Borrow<Q> { self.0.get(name) }
            pub fn first(&self) -> Option<(&Name, &Count)> { self.0.first_key_value() }
            pub fn pour(&mut self, other: Self) { self.0.extend(other.0) }
            pub fn names(&self) -> Vec<Name> where Name: Clone { self.0.keys().cloned().collect() }
        }
        impl<'a, K, V> IntoIterator for &'a Stock<K, V> {
            type Item = (&'a K, &'a V);
            type IntoIter = std::collections::btree_map::Iter<'a, K, V>;
            fn into_iter(self) -> Self::IntoIter { self.0.iter() }
        }
        pub struct Days(Vec<u32>);
        impl Days { pub fn new() -> Self { Self(Vec::new()) } }
        impl<'a> IntoIterator for &'a Days {
            type Item = &'a u32;
            type IntoIter = std::slice::Iter<'a, u32>;
            fn into_iter(self) -> Self::IntoIter { self.0.iter() }
        }
        pub fn pears<K: Ord, V>(name: K, count: V) -> Stock<K, V> { Stock(BTreeMap::from([(name, count)])) }
        pub fn close<T>(_: T) {}
        pub fn total<T>(of: Vec<T>) -> usize { of.len() }
        pub fn contains<T: PartialEq>(one: T, all: Vec<T>) -> bool { all.contains(&one) }
        pub fn holds<T: PartialEq>(all: Vec<T>, one: T) -> bool { all.contains(&one) }

        pub struct Value(());
        impl Value { pub fn size(&self) -> u32 { 1 } }
        pub struct Shelf<Value>(Vec<Value>);
        impl<T> Shelf<T> {
            pub fn new() -> Self { Self(Vec::new()) }
            pub fn add(&mut self, one: T) { self.0.push(one) }
            pub fn label(&self) -> crate::Value { crate::Value(()) }
        }
        pub fn tag<Value>(one: Value) -> (Value, crate::Value) { (one, crate::Value(())) }
        pub fn keep<item>(one: item) -> item { one }

        pub struct Rows<T>(Vec<T>);
        impl<T> Rows<T> { pub fn one(one: T) -> Self { Self(vec![one]) } }
        impl<'a, T: Clone> IntoIterator for &'a Rows<T> {
            type Item = &'a T;
            type IntoIter = std::slice::Iter<'a, T>;
            fn into_iter(self) -> Self::IntoIter { self.0.iter() }
        }
        pub struct Pile<T, S = Vec<T>>(S, std::marker::PhantomData<T>);
        impl<T> Pile<T> { pub fn one(one: T) -> Self { Self(vec![one], std::marker::PhantomData) } }
        impl<'a, T: Clone, S> IntoIterator for &'a Pile<T, S> where &'a S: IntoIterator {
            type Item = <&'a S as IntoIterator>::Item;
            type IntoIter = <&'a S as IntoIterator>::IntoIter;
            fn into_iter(self) -> Self::IntoIter { (&self.0).into_iter() }
        }
        pub struct Heap<T, S = Vec<T>>(S, std::marker::PhantomData<T>);
        impl<T> Heap<T> { pub fn one(one: T) -> Self { Self(vec![one], std::marker::PhantomData) } }
        impl<'a, T, S> IntoIterator for &'a Heap<T, S> where &'a S: IntoIterator {
            type Item = <&'a S as IntoIterator>::Item;
            type IntoIter = <&'a S as IntoIterator>::IntoIter;
            fn into_iter(self) -> Self::IntoIter { (&self.0).into_iter() }
        }
        pub struct Stack<T, S = Vec<T>>(S, std::marker::PhantomData<T>);
        impl<T> Stack<T> { pub fn one(one: T) -> Self { Self(vec![one], std::marker::PhantomData) } }
        impl<'a, T: Clone, S, U> IntoIterator for &'a Stack<T, S> where &'a S: IntoIterator<Item = U> {
            type Item = U;
            type IntoIter = <&'a S as IntoIterator>::IntoIter;
            fn into_iter(self) -> Self::IntoIter { (&self.0).into_iter() }
        }
        pub struct Bell<T>(T);
        impl<T> Bell<T> { pub fn one(one: T) -> Self { Self(one) } }
        impl<'a, T: Clone> Iterator for &'a Bell<T> {
            type Item = T;
            fn next(&mut self) -> Option<T> { Some(self.0.clone()) }
        }
        """
      And the Luau types of `shop` are in my project

    Scenario: A correct script is accepted, and can name the type
      Given a file `main.luau` containing:
        """
        --!strict
        local shop = require("@rust/shop")
        local function fill(stock: shop.Stock<string, number>)
          stock:put("pears", 3)
        end
        local mine: shop.Stock<string, number> = shop.Stock.new()
        fill(mine)
        mine:pour(shop.Stock.new())
        local before = mine:put("apples", 5)
        local count = mine:count("pears")
        if before and count then print(before + count) end
        local name, first = mine:first()
        if name and first then print(name:upper(), first + 1) end
        for fruit, many in mine do print(fruit:upper(), many + 1) end
        for day in shop.Days.new() do print(day + 1) end
        shop.close({})
        shop.close(mine)
        print(shop.total({ "pears", "apples" }) + shop.total(mine:names()))
        print(shop.contains("pears", { "pears" }), shop.contains("pears", mine:names()))
        print(shop.holds({ "pears" }, "pears"), shop.holds(mine:names(), "pears"))
        local shelf: shop.Shelf<string> = shop.Shelf.new()
        shelf:add("pear")
        local label: shop.Value = shelf:label()
        local tagged, tag = shop.tag("pear")
        print(label:size(), tagged:upper(), tag:size(), shop.keep(1) + 1)
        for row in shop.Rows.one("pear") do print(row:upper()) end
        for row in shop.Pile.one("pear") do print(row:upper()) end
        for row in shop.Heap.one("pear") do print(row:upper()) end
        for row in shop.Stack.one("pear") do print(row:upper()) end
        for row in shop.Bell.one("pear") do print(row:upper()) end
        """
      When I check `main.luau` with Luau's type checker
      Then it finds nothing

    Scenario Outline: A mistake is reported with its line
      Given a file `main.luau` containing:
        """
        --!strict
        local shop = require("@rust/shop")
        local mine = shop.pears("pears", 3)
        <mistake>
        """
      When I check `main.luau` with Luau's type checker
      Then it reports line 4, and no other

      Examples:
        | mistake                                                    |
        | mine:put(5, 5)                                             |
        | print(mine, shop.pears({}, 3))                             |
        | mine:put("pears", "three")                                 |
        | mine:count(5)                                              |
        | mine:push("pears", 3)                                      |
        | mine:pour(shop.pears(3, 3))                                |
        | for name in mine do print(name + 1) end                    |
        | for _, count in mine do print(count:upper()) end           |
        | print(mine) for day in shop.Days.new() do day:upper() end  |
        | print(mine) for row in shop.Rows.one(3) do row:upper() end |
        | print(mine) for row in shop.Pile.one(3) do row:upper() end |
        | print(mine) for row in shop.Heap.one(3) do row:upper() end |
        | print(mine) for row in shop.Stack.one(3) do row:upper() end |
        | print(mine) for row in shop.Bell.one(3) do row:upper() end |
        | print(mine, shop.Shelf.new():label():upper())              |
        | print(mine) local _, tag = shop.tag("pear") tag:upper()    |
        | print(mine, shop.keep({}))                                 |
        | print(mine, shop.total(5))                                 |
        | print(shop.total(mine))                                    |

  Rule: A type of another crate is the same one in the types of both

    Background:
      Given a Rust crate `shop` containing:
        """
        pub use std::time::Duration as Age;
        pub struct Till(());
        impl Till { pub fn new() -> Self { Self(()) } }
        pub fn age() -> std::time::Duration { std::time::Duration::ZERO }
        pub fn wait(_: std::time::Duration) {}
        pub fn opened() -> std::time::Instant { std::time::Instant::now() }
        """
      And the Luau types of `shop` are in my project
      And the Luau types of `std` are in my project

    Scenario: A correct script is accepted
      Given a file `main.luau` containing:
        """
        --!strict
        local shop = require("@rust/shop")
        local std = require("@rust/std")
        shop.wait(std.time.Duration.from_secs(1))
        std.thread.sleep(shop.age())
        local seconds = std.time.Duration.as_secs(shop.age())
        print(seconds, shop.opened():elapsed(), std.time.Instant.elapsed(shop.opened()))
        """
      When I check `main.luau` with Luau's type checker
      Then it finds nothing

    Scenario Outline: A mistake is reported with its line
      Given a file `main.luau` containing:
        """
        --!strict
        local shop = require("@rust/shop")
        local std = require("@rust/std")
        <mistake>
        """
      When I check `main.luau` with Luau's type checker
      Then it reports line 4, and no other

      Examples:
        | mistake                                                     |
        | shop.wait(std.time.Instant.now())                           |
        | std.thread.sleep(shop.opened())                             |
        | std.thread.sleep(shop.Till.new())                           |
        | print(shop) std.collections.BTreeMap.new():push("pears", 3) |

  Rule: If a crate uses two versions of another one, their types are different types

    Scenario: A value of the old version is a mistake for a function that takes the new one
      Given a Rust crate `prices`, which `inventory` calls `old`, containing:
        """
        pub struct Price(());
        impl Price { pub fn new() -> Self { Self(()) } }
        """
      And a Rust crate `prices`, which `inventory` calls `new`, containing:
        """
        pub struct Price(());
        impl Price { pub fn new() -> Self { Self(()) } }
        """
      And a Rust crate `inventory` containing:
        """
        pub use old::Price as Old;
        pub use new::Price as New;
        pub fn add(_: New) {}
        """
      And the Luau types of `inventory` are in my project
      And a file `main.luau` containing:
        """
        --!strict
        local inventory = require("@rust/inventory")
        inventory.add(inventory.Old.new())
        """
      When I check `main.luau` with Luau's type checker
      Then it reports line 3, and no other

  Rule: Rust's standard library goes the same way

    Background:
      Given the Luau types of `std` are in my project

    Scenario: A correct script is accepted
      Given a file `main.luau` containing:
        """
        --!strict
        local std = require("@rust/std")
        local text: string = std.fs.read_to_string("notes.txt")
        print(text, std.fs.copy("notes.txt", "copy.txt"):tonumber())
        """
      When I check `main.luau` with Luau's type checker
      Then it finds nothing

    Scenario Outline: A mistake is reported with its line
      Given a file `main.luau` containing:
        """
        --!strict
        local std = require("@rust/std")
        <mistake>
        """
      When I check `main.luau` with Luau's type checker
      Then it reports line 3, and no other

      Examples:
        | mistake                  |
        | std.fs.read_to_string(5) |
        | std.fs.read_to_text("a") |
        | std.mem.transmute(1)     |
