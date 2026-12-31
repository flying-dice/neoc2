Feature: Use a native module
  As a script author
  I want to load the functions of a Rust library as I load any other module
  So that my scripts can do what Luau cannot, and I need neither Rust nor a compiler

  A native module is a file `native.luau` with the Luau types of its functions, and next to it the library for the system: `native.so` on Linux, `native.dylib` on a Mac, `native.dll` on Windows. `neoc install` puts them there. A Rust developer makes the library with the crate `neoc-module`.

  The library and `neoc` are built apart. What both rely on follows the decision "Let native modules only describe themselves", so a new version of `neoc`, Rust or Luau does not break a library.

  A script needs the [permission](017-decide-what-a-script-may-reach.feature) for the module, by its name: that of its folder, which for a package is the
  name of the repository in lower case. The module can do whatever a program can, so allow only one that you trust like a program. A mistake in its unsafe code can end `neoc`.

  A name means one module for the whole run. A second one with the same name from somewhere else is an error, also if everything is allowed.
  All versions of a package in one project have one permission together, but each version loads its own library.
  Behind `--allow` and a space, a name such as `-pears` would be a flag. So it is `--allow=-pears`. `--allow` takes names with English letters, digits,
  `-`, `_` and `.`. A folder with any other name needs `-A`, and neoc does not ask for it at a
  terminal. One that starts with `@` is refused even with `-A`, because those names are neoc's own.

  A call holds up the whole script until it returns, unless the module says that it can take long. Nothing can stop the function meanwhile: no limit, and no end of another VM.

  Background:
    Given the folder `pears` has the native module with these functions:
      """
      fn count() -> i32                                 // returns 3
      fn copies(text: &str, count: u8) -> String
      fn first_word(text: &str) -> &str
      fn second_word(text: &str) -> Option<&str>
      fn sell(count: u32) -> Result<u32, SoldOut>       // of 3 pears
      fn list(options: Data) -> Data                    // the name and size of each pear, from the size `smallest` on
      fn size_of(name: &str) -> Option<f64>
      fn split(text: &str) -> (&str, &str)              // the first word, and what follows it
      fn find(name: &str) -> Option<(f64, u32)>         // the size and the place of a pear
      fn weigh(count: Option<u64>) -> Option<u64>       // of 150 grams each
      fn visit() -> u32                                 // how often it was called
      fn broken()                                       // panics with "a bug"
      mod numbers {
          fn largest() -> u64
          fn position(position: usize) -> usize
      }
      """

  Scenario Outline: A script calls its functions as any others
    Given a file `main.luau` containing:
      """
      local pears = require("./pears/native")
      print(<call>)
      """
    When I run `neoc --allow pears main.luau`
    Then stdout is "<result>"

    Examples:
      | call                              | result               |
      | pears.count()                     | 3                    |
      | pears.copies("ab", 3)             | ababab               |
      | pears.first_word("green pears")   | green                |
      | pears.second_word("green pears")  | pears                |
      | pears.second_word("pears")        | nil                  |
      | pears.second_word("pears  ")      | nil                  |
      | pears.second_word("green  pears") | pears                |
      | pears.sell(1)                     | 2                    |
      | pears.numbers.largest()           | 18446744073709551615 |
      | pears.numbers.position(7)         | 7                    |
      | #pears.list()                     | 2                    |
      | pears.list({ smallest = 4 })[1].name | Williams          |
      | pears.size_of("Conference")       | 3                    |
      | pears.size_of("Williams")         | 5                    |
      | pears.size_of("Beth")             | nil                  |
      | select(2, pcall(pears.sell, 4)).code | sold_out          |
      | table.concat({ pears.split("green pears") }, "+") | green+pears |
      | select("#", pears.split("pears")) | 2                    |
      | table.concat({ pears.find("Williams") }, "+") | 5+2      |
      | select("#", pears.find("Beth"))   | 1                    |
      | pears.find("Beth")                | nil                  |
      | pears.weigh(3)                    | 450                  |
      | typeof(pears.weigh(3))            | u64                  |
      | pears.weigh(pears.weigh(1))       | 22500                |
      | pears.weigh()                     | nil                  |
      | pears.weigh(nil)                  | nil                  |

  Scenario Outline: A mistake is an error in the script
    Given a file `main.luau` containing:
      """
      local pears = require("./pears/native")
      <call>
      """
    When I run `neoc --allow pears main.luau`
    Then it exits with status 1
    And stderr contains "<error>"

    Examples:
      | call                         | error                                                                              |
      | pears.copies("ab", 256)      | main.luau:2: invalid argument #2 to 'copies' (whole number from 0 to 255 expected) |
      | pears.copies()               | main.luau:2: missing argument #1 to 'copies'                                       |
      | pears.list({ order = print }) | main.luau:2: invalid argument #1 to 'list' (plain data expected, without a value of the type function) |
      | pears.sell(4)                | main.luau:2: there are no pears                                                    |
      | pears.broken()               | main.luau:2: broken: a bug                                                         |
      | pears.count = nil            | attempt to modify a readonly table                                                 |
      | pears.split()                | main.luau:2: missing argument #1 to 'split'                                        |
      | pears.split({})              | main.luau:2: invalid argument #1 to 'split' (string expected, got table)           |
      | pears.weigh("3")             | main.luau:2: invalid argument #1 to 'weigh' (u64 expected, got string)             |
      | pears.weigh(-1)              | main.luau:2: invalid argument #1 to 'weigh' (whole number from 0 to 18446744073709551615 expected) |

  Scenario Outline: A library that cannot be used says why
    Given a file `main.luau` containing:
      """
      require("./plums/native")
      """
    And a file `plums/native.luau` containing:
      """
      return nil
      """
    And the library `plums/native` is <library>
    When I run `neoc --allow plums main.luau`
    Then it exits with status 1
    And stderr contains "main.luau:1: could not load the native module './plums/native.luau'"
    And stderr contains "<error>"

    Examples:
      | library              | error                    |
      | for another system   | it is for another system |
      | not made for neoc    | made for another version of neoc, or is no module |

  Scenario: A folder with the name of a library is none
    Given a file `main.luau` containing:
      """
      print(require("./plums/native"))
      """
    And a file `plums/native.luau` containing:
      """
      return "plums"
      """
    And the library `plums/native` is a folder
    When I run `neoc main.luau`
    Then stdout is "plums"

  Scenario: A library that the system cannot open
    Given a file `plums/native.luau` containing:
      """
      return nil
      """
    And the library `plums/native` is damaged
    And a file `main.luau` containing:
      """
      require("./plums/native")
      """
    When I run `neoc --allow plums main.luau`
    Then it exits with status 1
    And stderr says what the system has against it

  Scenario Outline: A library is loaded if neoc has what its package needs
    A package says it in its `loom.config.luau`. A folder that is not from `neoc install` needs none, so there one that neoc cannot read says nothing.

    Given a file `main.luau` containing:
      """
      print(require("./pears/native").count())
      """
    And a file `pears/loom.config.luau` containing:
      """
      <manifest>
      """
    When I run `neoc --allow pears main.luau`
    Then stdout is "3"

    Examples:
      | manifest                                                 |
      | return { native = { needs = { "objects", "spawn" } } }   |
      | return { native = { needs = {} } }                       |
      | return { package = { name = "pears" } }                  |
      | return 1 +                                               |

  Scenario Outline: A library that needs what neoc does not have is not opened
    The library is damaged, so to open it would be another error.

    Given a file `plums/native.luau` containing:
      """
      return nil
      """
    And a file `plums/loom.config.luau` containing:
      """
      return { native = { needs = <needs> } }
      """
    And the library `plums/native` is damaged
    And a file `main.luau` containing:
      """
      require("./plums/native")
      """
    When I run `neoc --allow plums main.luau`
    Then it exits with status 1
    And stderr contains "main.luau:1: could not load the native module './plums/native.luau': <reason>"

    Examples:
      | needs                  | reason                                              |
      | { "futures" }          | it needs a newer version of neoc, for `futures`     |
      | { "spawn", "teleport" } | it needs a newer version of neoc, for `teleport`   |
      | "objects"              | loom.config.luau: `needs` in `native` is not a list |

  Scenario Outline: A package from `neoc install` whose manifest is broken is not opened
    The library is damaged, so to open it would be another error. `neoc install` leaves a file `.installed` with each package.

    Given a file `neoc_packages/github.com/example/plums@v1.0.0/.installed` containing:
      """
      """
    And a file `neoc_packages/github.com/example/plums@v1.0.0/plums/native.luau` containing:
      """
      return nil
      """
    And a file `neoc_packages/github.com/example/plums@v1.0.0/plums/<file>` containing:
      """
      <manifest>
      """
    And the library `neoc_packages/github.com/example/plums@v1.0.0/plums/native` is damaged
    And a file `main.luau` containing:
      """
      require("./neoc_packages/github.com/example/plums@v1.0.0/plums/native")
      """
    When I run `neoc --allow plums main.luau`
    Then it exits with status 1
    And stderr contains "plums/native.luau': loom.config.luau: "
    And stderr contains "<advice>"

    Examples:
      | file             | manifest                                | advice                                                  |
      | loom.config.luau | return { native = { needs = { "spawn" } | Delete the folder neoc_packages and run `neoc install`  |
      | other.luau       | return {}                               | Delete the folder neoc_packages and run `neoc install`  |
      | loom.config.luau | return { package = {}, native = false } | Delete the folder neoc_packages and run `neoc install`  |
      | loom.config.luau | return { native = { needs = {} } }      | `native` needs a list `systems`                         |
      | loom.config.luau | return { native = { systems = { false } } } | `native` needs a list `systems`                         |
      | loom.config.luau | return { native = { systems = { "a", b = "c" } } } | `native` needs a list `systems`                         |
      | loom.config.luau | return { native = { systems = { "a" }, needs = 1 } } | `needs` in `native` is not a list of names              |

  Scenario: A file `.installed` of another program says nothing about a native module
    Given a file `.installed` containing:
      """
      """
    And a file `main.luau` containing:
      """
      print(require("./pears/native").count())
      """
    When I run `neoc --allow pears main.luau`
    Then stdout is "3"

  Scenario: The permission comes before what a package needs
    Given a file `plums/native.luau` containing:
      """
      return nil
      """
    And a file `plums/loom.config.luau` containing:
      """
      return { native = { needs = { "futures" } } }
      """
    And the library `plums/native` is damaged
    And a file `main.luau` containing:
      """
      require("./plums/native")
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "main.luau:1: permission denied for module `plums`"

  Scenario: Several VMs share a library
    Given the folder `nursery` has the example `nursery` as a package
    And a file `main.luau` containing:
      """
      local pears = require("./pears/native")
      local others = require("./nursery").create_vm("./pears/native")
      pears.visit()
      print(others.visit())
      """
    When I run `neoc --allow pears,nursery main.luau`
    Then stdout is "2"

  Rule: A function that takes long does not hold up the script

    The module says which functions these are. To the script they look like any other: the coroutine that calls one gets the result when it is there, and
    the others go on. What the function does meanwhile, such as a search on all cores, stays inside of the module.

    Up to 512 of them run at the same time, for all VMs of a script together, and more wait for their turn. A script ends only once they have returned, also if it closes the
    coroutine that called one, as with every call that waits. If a limit or `exit` ends it before, one that has not started yet is not called any
    more. The end of `neoc` ends all of them wherever they are.

    A script can call one only where it can wait. That is not in a metamethod such as `__index`, or in a function for `table.sort` or `string.gsub`, where it does not run.
    If a module calls one while it loads, `require` fails, as for all that waits. The call and the rest of the module still run.

    Background:
      Given these functions of the module can take long:
        """
        fn meet(name: &str) -> Option<&str>           // returns the name once two calls are in it, or `None` after 10 seconds
        fn ripen(milliseconds: u32)                   // returns after this time
        fn sell_later(count: u32) -> Result<u32, SoldOut>
        fn broken_later()                             // panics with "a bug"
        """

    Scenario: Others have their turn meanwhile
      Given the folder `nursery` has the example `nursery` as a package
      And a file `main.luau` containing:
        """
        local task = require("./nursery")
        local pears = require("./pears/native")
        local is_ripe = false
        task.spawn(function()
          pears.ripen(500)
          is_ripe = true
        end)
        local turns = 0
        while not is_ripe and turns < 1000 do
          turns += 1
          task.wait(0.01)
        end
        print(is_ripe and turns > 5)
        """
      When I run `neoc --allow pears,nursery main.luau`
      Then stdout is "true"

    Scenario: Several run at the same time
      Given the folder `nursery` has the example `nursery` as a package
      And a file `main.luau` containing:
        """
        local task = require("./nursery")
        local pears = require("./pears/native")
        for _, name in { "Conference", "Williams" } do
          task.spawn(function() print(pears.meet(name)) end)
        end
        """
      When I run `neoc --allow pears,nursery main.luau`
      Then it prints a line containing "Conference"
      And it prints a line containing "Williams"

    Scenario Outline: A mistake is an error where the script calls the function
      Given a file `main.luau` containing:
        """
        local pears = require("./pears/native")
        pears.<call>
        """
      When I run `neoc --allow pears main.luau`
      Then it exits with status 1
      And stderr contains "<error>"

      Examples:
        | call             | error                                                                                      |
        | sell_later(4)    | main.luau:2: there are no pears                                                            |
        | sell_later(-1)   | main.luau:2: invalid argument #1 to 'sell_later' (whole number from 0 to 4294967295 expected) |
        | broken_later()   | main.luau:2: broken_later: a bug                                                           |

    Scenario: A function that takes long cannot be called where a script cannot wait
      Given a file `main.luau` containing:
        """
        local pears = require("./pears/native")
        print(pcall(table.sort, { 2, 1 }, function() pears.sell_later(4) end))
        pears.ripen(100)
        print("ripe")
        """
      When I run `neoc --allow pears main.luau`
      Then it prints a line containing "attempt to yield across metamethod/C-call boundary"
      And it prints a line containing "ripe"
      And it exits with status 0

    Scenario: The end of neoc ends a function wherever it is
      Given the folder `nursery` has the example `nursery` as a package
      And the folder `ledger` has the example `ledger` as a package
      And a file `main.luau` containing:
        """
        local task = require("./nursery")
        local pears = require("./pears/native")
        task.spawn(pears.ripen, 60000)
        task.wait(0.05)
        require("./ledger").exit(0)
        """
      When I run `neoc --allow pears,ledger,nursery main.luau`
      Then it exits with status 0
      And it finishes within 5000 ms

    Scenario: A search on several threads is a plain function to the script
      Given the folder `glob` has the example `glob`, whose `find` searches a folder on several threads
      And a file `shop/pears/green.luau` containing:
        """
        """
      And a file `shop/plums.luau` containing:
        """
        """
      And a file `shop/prices.txt` containing:
        """
        """
      And a file `main.luau` containing:
        """
        local glob = require("./glob/native")
        for _, path in glob.find("shop", "**/*.luau") do print(path) end
        print(#glob.find("shop", "#*"))
        print(select(2, pcall(glob.find, "shop", "{")).code)
        print(select(2, pcall(glob.find, "shop/plums.luau", "*")).code)
        """
      When I run `neoc --allow glob main.luau`
      Then stdout is:
        """
        shop/pears/green.luau
        shop/plums.luau
        0
        pattern
        io
        """

  Rule: A module can hand over objects with methods

    It follows the decision "Let native modules hand over objects".

    Background:
      Given the folder `shelf` has the example `shelf`, with this type and these functions:
        """
        struct Shelf                                      // counts in `freed` when it is freed
        fn open() -> Shelf
        fn open_loud() -> Shelf                           // writes "goodbye" when it is freed
        fn open_fragile() -> Shelf                        // panics with "it broke" when it is freed
        fn freed() -> u32                                 // how many shelves were freed
        fn count_together(one: &Shelf, other: &Shelf) -> u32
        impl Shelf {
            fn put(&mut self, fruit: &str)
            fn count(&self) -> u32
            fn pour(&mut self, other: Shelf)              // takes the other shelf
            fn copy(&self) -> Option<Shelf>               // none for a shelf without fruit
            fn close(self) -> Result<(), StillFull>       // takes the shelf, and fails if there is fruit on it
            // A script can loop over its fruit.
        }
        """

    Scenario: A script calls the methods of an object, and closes it
      Given a file `main.luau` containing:
        """
        local shelf = require("./shelf/native")
        local mine = shelf.open()
        mine:put("pear")
        print(mine:count(), shelf.freed())
        print(pcall(function() mine:close() end))
        print(shelf.freed(), typeof(mine))
        """
      When I run `neoc --allow shelf main.luau`
      Then stdout is:
        """
        1	0
        false	./main.luau:5: the shelf is still full
        1	Shelf
        """

    Scenario Outline: A wrong use is an error, and frees nothing
      Given a file `main.luau` containing:
        """
        local shelf = require("./shelf/native")
        local mine, other = shelf.open(), shelf.open()
        other:close()
        print(pcall(function() <use> end))
        print(shelf.freed(), mine:count())
        """
      When I run `neoc --allow shelf main.luau`
      Then it prints a line containing "<error>"
      And it prints a line containing "1	0"

      Examples:
        | use              | error                              |
        | other:count()    | the Shelf is gone, 'close' took it |
        | other:close()    | the Shelf is gone, 'close' took it |
        | mine:pour(other) | the Shelf is gone, 'close' took it |
        | mine:pour(mine)  | this call uses the Shelf already   |
        | mine:pour({})    | invalid argument #2 to 'pour'      |
        | mine:put()       | missing argument #2 to 'put'       |

    Scenario: One call can read an object twice
      Given a file `main.luau` containing:
        """
        local shelf = require("./shelf/native")
        local mine = shelf.open()
        mine:put("pear")
        print(shelf.count_together(mine, mine))
        """
      When I run `neoc --allow shelf main.luau`
      Then stdout is "2"

    Scenario: A script loops over an object
      Given a file `main.luau` containing:
        """
        local shelf = require("./shelf/native")
        local mine = shelf.open()
        mine:put("pear")
        mine:put("plum")
        for fruit in mine do
            print(fruit, mine:count())
        end
        """
      When I run `neoc --allow shelf main.luau`
      Then stdout is:
        """
        pear	2
        plum	2
        """

    Scenario: A change of an object ends the loop over it
      Given a file `main.luau` containing:
        """
        local shelf = require("./shelf/native")
        local mine = shelf.open()
        mine:put("pear")
        print(pcall(function()
            for _ in mine do mine:put("fig") end
        end))
        print(mine:count())
        """
      When I run `neoc --allow shelf main.luau`
      Then stdout is:
        """
        false	./main.luau:5: 'put' ended this loop, because it can change the Shelf. Change it after the loop instead
        2
        """

    Scenario: A function returns an object only if there is one
      Given a file `main.luau` containing:
        """
        local shelf = require("./shelf/native")
        local mine = shelf.open()
        print(mine:copy())
        mine:put("pear")
        local copy = mine:copy()
        print(typeof(copy), copy:count())
        """
      When I run `neoc --allow shelf main.luau`
      Then stdout is:
        """
        nil
        Shelf	1
        """

    Scenario: The end of the script frees what it has left, once
      Given a file `main.luau` containing:
        """
        local shelf = require("./shelf/native")
        local closed, kept = shelf.open_loud(), shelf.open_loud()
        shelf.open_loud()
        closed:close()
        """
      When I run `neoc --allow shelf main.luau`
      Then stdout is:
        """
        goodbye
        goodbye
        goodbye
        """

    Scenario: A module that panics when its objects are freed ends neither the script nor neoc
      Given a file `main.luau` containing:
        """
        local shelf = require("./shelf/native")
        shelf.open_fragile()
        while shelf.freed() == 0 do table.create(100) end
        print("on")
        """
      When I run `neoc --allow shelf main.luau`
      Then stdout is "on"
      And stderr contains "it broke"
      And it exits with status 0

    Scenario: Large objects that a script forgets are freed while it runs
      It follows the decision "Count what native libraries hold". The library says how many bytes it holds, and that is no limit: what a script still has stays.

      Given a file `main.luau` containing:
        """
        local shelf = require("./shelf/native")
        local fruit = string.rep("x", 2 ^ 20)
        for _ = 1, 300 do shelf.open():put(fruit) end
        print(shelf.freed() > 150)
        local before, kept = shelf.freed(), {}
        for n = 1, 100 do
          kept[n] = shelf.open()
          kept[n]:put(fruit)
        end
        for _, mine in kept do assert(mine:count() == 1) end
        print(shelf.freed() - before <= 150)
        """
      When I run `neoc --allow shelf main.luau`
      Then stdout is:
        """
        true
        true
        """
      And it exits with status 0

  Rule: A module can keep what a script chooses

    A module can have a map, a list or another container whose keys and values the script chooses. Each is a boolean, a number, a text, a `u64` or an `i64`, and comes back as it went in. Tables, functions and objects cannot be in one. A function that only takes a value, as Rust's `drop` does, takes any: an object is gone for the script then, and freed if the function drops it.

    Background:
      Given the folder `stock` has the example `stock`, with this type and these functions:
        """
        struct Prices(BTreeMap<Item, Item>)               // prices by item, both of which the script chooses
        fn open() -> Prices
        impl Prices {
            fn set(&mut self, item: Key, price: Item) -> Option<Item>   // returns the price that the item had
            fn get(&self, item: Key) -> Option<Item>
            fn remove(&mut self, item: Key) -> Option<Item>
            fn count(&self) -> u64
            // A script can loop over its items.
        }
        """

    Scenario: A script fills a map and loops over its keys
      Given a file `main.luau` containing:
        """
        local stock = require("./stock/native")
        local prices = stock.open()
        print(prices:set("plums", 3), prices:set("pears", 2), prices:set("plums", 4))
        for item in prices do
            print(item, prices:get(item))
        end
        print(prices:remove("pears"), prices:get("pears"), prices:count())
        """
      When I run `neoc --allow stock main.luau`
      Then stdout is:
        """
        nil	nil	3
        pears	2
        plums	4
        2	nil	1
        """

    Scenario: Keys can be of different types
      Given a file `main.luau` containing:
        """
        local stock = require("./stock/native")
        local prices = stock.open()
        for _, item in { "pears", 10, true, 2.5, "apples" } do
            prices:set(item, 1)
        end
        for item in prices do
            print(typeof(item), item)
        end
        """
      When I run `neoc --allow stock main.luau`
      Then stdout is:
        """
        boolean	true
        number	2.5
        number	10
        string	apples
        string	pears
        """

    Scenario: What comes back is what went in
      Given a file `main.luau` containing:
        """
        local stock = require("./stock/native")
        local prices = stock.open()
        prices:set("plums", 3)
        local u64 = prices:count()
        for _, value in { false, -1.5, "a\0b", "\255", u64 } do
            prices:set(value, value)
            local back = prices:get(value)
            print(typeof(back), back == value)
        end
        """
      When I run `neoc --allow stock main.luau`
      Then stdout is:
        """
        boolean	true
        number	true
        string	true
        string	true
        u64	true
        """

    Scenario Outline: What cannot be in a map is refused
      Given a file `main.luau` containing:
        """
        local stock = require("./stock/native")
        local prices = stock.open()
        print(pcall(function() <use> end))
        print(prices:count())
        """
      When I run `neoc --allow stock main.luau`
      Then it prints a line containing "<error>"
      And it prints a line containing "0"

      Examples:
        | use                  | error                                                                                            |
        | prices:set(0 / 0, 1) | invalid argument #2 to 'set' (NaN cannot be compared)                                            |
        | prices:set({}, 1)    | invalid argument #2 to 'set' (boolean, number, string, u64 or i64 expected, got table)           |
        | prices:set(1, {})    | invalid argument #3 to 'set' (boolean, number, string, u64 or i64 expected, got table)           |

  Rule: Two modules never share a type

    Each was built apart, so what one hands over is no object to the other, also if both call its type the same.

    Background:
      Given the folder `clock` has the example `clock`, with this type and these functions:
        """
        struct Duration                                   // of Rust's standard library, counts in `freed` when it is freed
        fn Duration.from_secs_f64(seconds: f64) -> Duration
        fn freed() -> u32                                 // how many durations of this module were freed
        impl Duration {
            fn as_secs_f64(&self) -> f64
            fn checked_sub(&self, other: &Duration) -> Option<Duration>
        }
        """
      And the folder `timer` has the example `timer`, with this type and these functions:
        """
        struct Duration                                   // its own, counts in `freed` when it is freed
        fn Duration.from_secs_f64(seconds: f64) -> Duration
        fn wait_ms(duration: &Duration) -> f64            // how long a timer would wait
        fn double(duration: &mut Duration)
        fn stop(duration: Duration)                       // takes it
        fn freed() -> u32                                 // how many durations of this module were freed
        impl Duration {
            fn as_secs_f64(&self) -> f64
        }
        """

    Scenario Outline: An object of another module is refused with the reason, and nothing is freed
      Given a file `main.luau` containing:
        """
        local clock = require("./clock/native")
        local timer = require("./timer/native")
        local theirs = clock.Duration.from_secs_f64(1.5)
        print(pcall(function() timer.<function>(theirs) end))
        print(clock.freed(), timer.freed(), theirs:as_secs_f64())
        """
      When I run `neoc --allow clock,timer main.luau`
      Then stdout is:
        """
        false	./main.luau:4: invalid argument #1 to '<function>' (this Duration is of another module, which has a type of its own. Convert it by its value)
        0	0	1.5
        """

      Examples:
        | function |
        | wait_ms  |
        | double   |
        | stop     |

    Scenario: A script converts an object of another module by its value
      Given a file `main.luau` containing:
        """
        local clock = require("./clock/native")
        local timer = require("./timer/native")
        local two, half = clock.Duration.from_secs_f64(2), clock.Duration.from_secs_f64(0.5)
        local theirs = two:checked_sub(half)
        print(timer.wait_ms(timer.Duration.from_secs_f64(theirs:as_secs_f64())))
        print(half:checked_sub(two))
        """
      When I run `neoc --allow clock,timer main.luau`
      Then stdout is:
        """
        1500
        nil
        """

    Scenario: `==` compares which object it is, not its value
      Two objects are equal only if they are one and the same, also if their values are. To compare values, compare what a method returns.

      Given a file `main.luau` containing:
        """
        local clock = require("./clock/native")
        local one, other = clock.Duration.from_secs_f64(2), clock.Duration.from_secs_f64(2)
        print(one == one, one == other)
        print(one:as_secs_f64() == other:as_secs_f64())
        """
      When I run `neoc --allow clock,timer main.luau`
      Then stdout is:
        """
        true	false
        true
        """

  Rule: A module can keep something open while scripts wait for it

    What stays open, such as a connection, stays in a runtime of the library. A method of an object starts an operation and returns a ticket, a function that
    can take long waits for the result, and a Luau file of the package joins the two. So the package needs nothing from neoc that the rules above do not have.

    Background:
      Given the folder `oven` has the example `oven` as a package, with this in it:
        """
        -- init.luau, which calls the library and waits
        function open(): Oven
        function Oven:bake(name, ticks, milliseconds?): string   // a tick takes 10 ms, and after 10 seconds it is too long
        function Oven:bake_all(names, ticks, on_loaf)            // calls `on_loaf` after each loaf
        function Oven:close()

        -- native, the library
        fn open() -> Oven                                        // counts in `closed` when what it has open is closed
        fn wait(ticket: &str) -> Result<Option<String>, BakeError>   // can take long
        fn cancel(ticket: &str) -> bool
        fn closed() -> u32
        fn baked() -> u32                                        // how many loaves were finished
        impl Oven {
            fn start(&mut self, name: &str, ticks: u32, milliseconds: u32) -> Result<String, BakeError>   // returns the ticket
            fn close(self)
        }
        """

    Scenario: One oven bakes one loaf after the other, while others have their turn
      Given the folder `nursery` has the example `nursery` as a package
      And a file `main.luau` containing:
        """
        local task = require("./nursery")
        local oven = require("./oven").open()
        task.spawn(function()
          print(oven:bake("pear", 20))
          print(oven:bake("plum", 1))
        end)
        print("meanwhile")
        """
      When I run `neoc --allow oven,nursery main.luau`
      Then stdout is:
        """
        meanwhile
        pear loaf 1
        plum loaf 2
        """

    Scenario Outline: An operation that fails says why, and the oven goes on
      Given a file `main.luau` containing:
        """
        local oven = require("./oven").open()
        local ok, problem = pcall(oven.bake, oven, <loaf>)
        print(ok, problem.code)
        print(oven:bake("pear", 1))
        """
      When I run `neoc --allow oven main.luau`
      Then stdout is:
        """
        false	<code>
        pear loaf 1
        """

      Examples:
        | loaf             | code            |
        | "", 1            | nothing_to_bake |
        | "plum", 1000, 50 | too_long        |

    Scenario: A canceled operation stops, and the oven goes on
      Given a file `main.luau` containing:
        """
        local ovens = require("./oven")
        local native = require("./oven/native")
        local oven = native.open()
        local ticket = oven:start("plum", 100, 10000)
        print(native.cancel(ticket), native.cancel(ticket), native.cancel("pears"))
        local _, problem = pcall(native.wait, ticket)
        print(problem.code)
        oven:close()
        local mine = ovens.open()
        local long = mine.native:start("plum", 100000, 100000)
        print(native.cancel(long))
        print(mine:bake("pear", 100), native.baked())
        """
      When I run `neoc --allow oven main.luau`
      Then stdout is:
        """
        true	false	false
        canceled
        true
        pear loaf 1	1
        """

    Scenario: To close an oven ends the wait for its operation
      Given the folder `nursery` has the example `nursery` as a package
      And a file `main.luau` containing:
        """
        local task = require("./nursery")
        local ovens = require("./oven")
        local native = require("./oven/native")
        local oven = ovens.open()
        task.spawn(function()
          local _, problem = pcall(oven.bake, oven, "plum", 100000, 100000)
          print(problem.code)
        end)
        task.wait(0.1)
        oven:close()
        for _ = 1, 1000 do
          if native.closed() > 0 then break end
          task.wait(0.01)
        end
        print(native.closed(), native.baked())
        """
      When I run `neoc --allow oven,nursery main.luau`
      Then it prints a line containing "gone"
      And it prints a line containing "1	0"
      And it exits with status 0

    Scenario: The collector closes an oven that the script has forgotten
      Given the folder `nursery` has the example `nursery` as a package
      And a file `main.luau` containing:
        """
        local task = require("./nursery")
        local ovens = require("./oven")
        local native = require("./oven/native")
        do ovens.open():bake("pear", 1) end
        for _ = 1, 1000 do
          if native.closed() > 0 then break end
          for _ = 1, 1000 do table.create(100) end
          task.wait(0.01)
        end
        for _ = 1, 1000 do table.create(1000) end
        print(native.closed())
        """
      When I run `neoc --allow oven,nursery main.luau`
      Then stdout is "1"

    Scenario: The end of a VM closes its ovens
      Given the folder `nursery` has the example `nursery` as a package
      And a file `kitchen.luau` containing:
        """
        local native = require("./oven/native")
        local oven = native.open()
        oven:start("plum", 100000, 100000)
        return { use = function() end }
        """
      And a file `main.luau` containing:
        """
        local task = require("./nursery")
        local native = require("./oven/native")
        do task.create_vm("./kitchen").use() end
        for _ = 1, 1000 do
          if native.closed() > 0 then break end
          for _ = 1, 1000 do table.create(100) end
          task.wait(0.01)
        end
        print(native.closed(), native.baked())
        local oven = native.open()
        oven:start("plum", 100000, 100000)
        """
      When I run `neoc --allow oven,nursery main.luau`
      Then stdout is "1	0"
      And it finishes within 5000 ms

    Scenario: A callback of the script runs in Luau between two loaves
      Given the folder `nursery` has the example `nursery` as a package
      And a file `main.luau` containing:
        """
        local task = require("./nursery")
        local oven = require("./oven").open()
        local names = {}
        for place = 1, 20 do names[place] = "pear" end
        local loaves = 0
        oven:bake_all(names, 1, function(loaf)
          loaves += 1
          if loaves == 20 then
            task.wait(0.01)
            print(loaf)
            print(oven:bake("plum", 1))
          end
        end)
        oven:bake_all({ "pear" }, 1, function() error("burnt") end)
        """
      When I run `neoc --allow oven,nursery main.luau`
      Then stdout is:
        """
        pear loaf 20
        plum loaf 21
        """
      And stderr contains "main.luau:14: burnt"
      And it exits with status 1

    Scenario: Each VM opens its own oven
      Given the folder `nursery` has the example `nursery` as a package
      And a file `kitchen.luau` containing:
        """
        local oven = require("./oven").open()
        return {
          bake = function(name: string) return oven:bake(name, 1) end,
          take = function(other) end,
        }
        """
      And a file `main.luau` containing:
        """
        local kitchen = require("./nursery").create_vm("./kitchen")
        local oven = require("./oven").open()
        print(oven:bake("pear", 1))
        print(kitchen.bake("plum"))
        print((pcall(kitchen.take, oven)), (pcall(kitchen.take, oven.native)))
        print(oven:bake("pear", 1))
        """
      When I run `neoc --allow oven,nursery main.luau`
      Then stdout is:
        """
        pear loaf 1
        plum loaf 1
        false	false
        pear loaf 2
        """

    Scenario: A closed coroutine does not cancel its operation
      Given the folder `nursery` has the example `nursery` as a package
      And a file `main.luau` containing:
        """
        local task = require("./nursery")
        local native = require("./oven/native")
        local oven = require("./oven").open()
        local baking = task.spawn(function()
          oven:bake("plum", 50)
          print("not here")
        end)
        coroutine.close(baking)
        for _ = 1, 1000 do
          if native.baked() > 0 then break end
          task.wait(0.01)
        end
        print(native.baked())
        oven:close()
        """
      When I run `neoc --allow oven,nursery main.luau`
      Then stdout is "1"
      And it exits with status 0

  Rule: A module can keep futures on the thread of their script

    The future of an `async fn` that uses state of its thread, such as a `thread_local!`, is not `Send`: it cannot go to a runtime of the library. So a call
    is an object that keeps the future, and only the thread of the script polls it. A function that can take long waits until the future wants that, and a Luau file
    of the package joins the two in a coroutine of its own. A future that nobody polls stands still, so that one cancels the call once the script has closed its coroutine.

    Background:
      Given the folder `hive` has the example `hive` as a package, with this in it:
        """
        -- init.luau, which polls and waits
        function open(name): Hive
        function Hive:gather(ticks): string                      // a tick takes 10 ms
        function Hive:close()

        -- native, the library
        fn open(name: &str) -> Result<Opening, Error>
        fn wait(ticket: &str) -> bool                            // can take long
        spawn, defer                                             // of neoc
        fn opened() -> u32                                       // how many hives, and how many are closed again
        fn closed() -> u32
        fn unfinished() -> u32                                   // how many calls were dropped before they had a result
        impl Hive {
            fn gather(&self, ticks: u32) -> Result<Gathering, Error>
            fn close(self) -> Result<Closing, Error>
        }
        impl Opening, Gathering and Closing {
            fn ticket(&self) -> &str
            fn poll(&mut self)                                   // the hive, the text or whether it is done, if it is there now
            fn cancel(self)
        }
        """

    Scenario: A script opens a hive, gathers and closes it, while others have their turn
      Given the folder `nursery` has the example `nursery` as a package
      And a file `main.luau` containing:
        """
        local task = require("./nursery")
        local hives = require("./hive")
        local native = require("./hive/native")
        task.spawn(function()
          local hive = hives.open("clover")
          print(hive:gather(20))
          print(hive:gather(1))
          hive:close()
          print(native.opened(), native.closed(), native.unfinished())
          print(select(2, pcall(hive.gather, hive, 1)))
        end)
        print("meanwhile")
        """
      When I run `neoc --allow hive,nursery main.luau`
      Then it prints a line containing "meanwhile"
      And it prints a line containing "clover load 1 in hive 1"
      And it prints a line containing "clover load 2 in hive 1"
      And it prints a line containing "1	1	0"
      And it prints a line containing "the Hive is gone, 'close' took it"
      And it exits with status 0

    Scenario: A canceled opening leaves no hive behind
      Given a file `main.luau` containing:
        """
        local native = require("./hive/native")
        local opening = native.open("clover")
        print(opening:poll(), native.opened(), native.closed())
        opening:cancel()
        print(native.closed(), native.unfinished())
        """
      When I run `neoc --allow hive main.luau`
      Then stdout is:
        """
        nil	1	0
        1	1
        """

    Scenario: To close a coroutine cancels the call that it waits for, and the hive goes on
      Given the folder `nursery` has the example `nursery` as a package
      And a file `main.luau` containing:
        """
        local task = require("./nursery")
        local hives = require("./hive")
        local native = require("./hive/native")
        local hive = hives.open("clover")
        local gathering = task.spawn(function()
          hive:gather(100000)
          print("not here")
        end)
        coroutine.close(gathering)
        while native.unfinished() == 0 do task.wait(0.01) end
        print(hive:gather(1))
        print(native.closed(), native.unfinished())
        """
      When I run `neoc --allow hive,nursery main.luau`
      Then stdout is:
        """
        clover load 1 in hive 1
        0	1
        """
      And it exits with status 0
      And it finishes within 5000 ms

    Scenario: Whoever resumes a coroutine early cannot give it or its next call a wrong result
      Given the folder `nursery` has the example `nursery` as a package
      And a file `main.luau` containing:
        """
        local task = require("./nursery")
        local hives = require("./hive")
        local hive = hives.open("clover")
        local has_gathered, waited = false, 0
        local gathering = task.spawn(function()
          print(hive:gather(5))
          has_gathered = true
          waited = task.wait(0.05)
        end)
        while not has_gathered do
          coroutine.resume(gathering, "early")
          task.wait()
        end
        while waited == 0 do task.wait(0.001) end
        print(waited >= 0.05)
        """
      When I run `neoc --allow hive,nursery main.luau`
      Then stdout is:
        """
        clover load 1 in hive 1
        true
        """

    Scenario: Where a script cannot wait, no call is started
      Given a file `main.luau` containing:
        """
        local hives = require("./hive")
        local native = require("./hive/native")
        local ok, problem = pcall(table.sort, { 2, 1 }, function() hives.open("clover") return false end)
        print(ok, string.match(problem, "attempt to yield"), native.opened(), native.unfinished())
        """
      When I run `neoc --allow hive main.luau`
      Then stdout is "false	attempt to yield	0	0"

    Scenario: Each VM has its own hive 1
      Given the folder `nursery` has the example `nursery` as a package
      And a file `apiary.luau` containing:
        """
        local hives = require("./hive")
        local hive
        return {
          open = function() hive = hives.open("heather") end,
          gather = function() return hive:gather(1) end,
          close = function() hive:close() end,
          take = function(other) end,
        }
        """
      And a file `main.luau` containing:
        """
        local apiary = require("./nursery").create_vm("./apiary")
        local hive = require("./hive").open("clover")
        apiary.open()
        print(hive:gather(1))
        print(apiary.gather())
        print((pcall(apiary.take, hive)), (pcall(apiary.take, hive.native)))
        apiary.close()
        print(hive:gather(1))
        """
      When I run `neoc --allow hive,nursery main.luau`
      Then stdout is:
        """
        clover load 1 in hive 1
        heather load 1 in hive 1
        false	false
        clover load 2 in hive 1
        """

    Scenario: The end of a VM closes its hive and drops its calls
      Given the folder `nursery` has the example `nursery` as a package
      And a file `apiary.luau` containing:
        """
        local hives = require("./hive")
        local hive, gathering
        return {
          use = function()
            hive = hives.open("heather")
            gathering = hive.native:gather(100000)
            gathering:poll()
          end,
        }
        """
      And a file `main.luau` containing:
        """
        local task = require("./nursery")
        local native = require("./hive/native")
        do task.create_vm("./apiary").use() end
        for _ = 1, 1000 do
          if native.closed() > 0 then break end
          for _ = 1, 1000 do table.create(100) end
          task.wait(0.01)
        end
        print(native.closed(), native.unfinished())
        local opening = native.open("clover")
        opening:poll()
        """
      When I run `neoc --allow hive,nursery main.luau`
      Then stdout is "1	1"
      And it finishes within 5000 ms

  Rule: A module can bring functions of neoc to its package

    A library cannot call `neoc` or Luau, but it can name functions of `neoc` that are to be in its tables: those that run tasks, make another VM,
    parse, compile, load and look at Luau, and give the arguments of the script. The script gets `neoc`'s own, under the permission for the module, and a
    Luau file of the package builds on them. So the package needs no other package, and `neoc` offers nothing new by name.

    Background:
      Given the folder `nursery` has the example `nursery` as a package, with this in it:
        """
        -- init.luau, which builds on what follows
        function yield()                                         // as `defer_self`, but queues nothing where it cannot wait
        function grow(name, milliseconds): string                // canceled if the calling coroutine is closed
        function grow_each(names, milliseconds, on_tree)         // calls `on_tree` after each one
        function run_source(name, source, ...): ...any           // compiles, loads and runs
        spawn, defer, delay, wait, resume, defer_self, create_vm          // those of `native.neoc`, as they are
        parse, parse_expr, create_span, resolve_module, type_of_module    // the same
        tend(milliseconds)                                       // `native.tend`, as it is

        -- native, the library
        mod neoc {    // of neoc
            spawn, defer, delay, wait, resume, defer_self, create_vm,
            parse, parse_expr, create_span, compile, load, resolve_module, type_of_module
        }
        fn start(name: &str, milliseconds: u32) -> Result<Seedling, NurseryError>  // grows on a thread, and is canceled when it is freed
        fn wait(ticket: &str) -> Result<Option<String>, NurseryError>              // can take long
        fn running() -> u32                                                        // how many seedlings grow
        fn canceled() -> u32
        fn tend(milliseconds: u32)                                                 // can take long, and stops early once nobody waits for it
        fn tending() -> u32                                                        // how many calls of `tend` run
        fn tended() -> u32                                                         // how many did all their time
        fn abandoned() -> u32                                                      // how many stopped early
        impl Seedling {
            fn ticket(&self) -> &str
            fn cancel(self)
        }
        """

    Scenario: A package runs tasks and calls a function of the script
      Given a file `main.luau` containing:
        """
        local nursery = require("./nursery")
        local has_grown, is_late = false, false
        nursery.spawn(function()
          print(nursery.grow("pear", 1))
          has_grown = true
        end)
        nursery.defer(print, "deferred")
        nursery.spawn(function()
          print("first")
          nursery.yield()
          print("third")
        end)
        print("meanwhile")
        while not has_grown do nursery.wait(0.001) end
        nursery.delay(0.001, function()
          print("later")
          is_late = true
        end)
        print("at once")
        while not is_late do nursery.wait(0.001) end
        nursery.grow_each({ "plum", "fig" }, 1, function(tree)
          nursery.wait(0.001)
          print(tree)
        end)
        """
      When I run `neoc --allow nursery main.luau`
      Then stdout is:
        """
        first
        meanwhile
        deferred
        third
        pear tree
        at once
        later
        plum tree
        fig tree
        """

    Scenario: An error in a task is told, and the others go on
      Given a file `main.luau` containing:
        """
        local nursery = require("./nursery")
        local has_failed, is_here = false, false
        nursery.spawn(function()
          nursery.wait(0.001)
          has_failed = true
          error("frost")
        end)
        while not has_failed do nursery.wait(0.001) end
        nursery.delay(0.001, function()
          print("still here")
          is_here = true
        end)
        while not is_here do nursery.wait(0.001) end
        print(nursery.grow("pear", 1))
        """
      When I run `neoc --allow nursery main.luau`
      Then stdout is:
        """
        still here
        pear tree
        """
      And stderr contains "main.luau:6: frost"
      And it exits with status 0

    Scenario: To close a coroutine cancels only what it waits for
      Given a file `main.luau` containing:
        """
        local nursery = require("./nursery")
        local native = require("./nursery/native")
        local has_grown = false
        local growing = nursery.spawn(function()
          print(nursery.grow("pear", 1))
          has_grown = true
          nursery.grow("plum", 600000)
          print("not here")
        end)
        while not has_grown do nursery.wait(0.001) end
        print(native.running(), native.canceled())
        coroutine.close(growing)
        while native.running() > 0 do nursery.wait(0.001) end
        print(native.canceled())
        """
      When I run `neoc --allow nursery main.luau`
      Then stdout is:
        """
        pear tree
        1	0
        1
        """
      And it exits with status 0
      And it finishes within 5000 ms

    Scenario: Whoever resumes a coroutine early cannot give it a wrong result
      Given a file `main.luau` containing:
        """
        local nursery = require("./nursery")
        local growing = nursery.spawn(function()
          print(nursery.grow("pear", 20), nursery.grow("plum", 1))
        end)
        coroutine.resume(growing, "early")
        nursery.spawn(growing, "early")

        -- At every turn, so also between the end of the wait and the turn that it gives the coroutine.
        local has_grown, waited = false, 0
        local restless = nursery.spawn(function()
          print(nursery.grow("fig", 5))
          has_grown = true
          waited = nursery.wait(0.05)
        end)
        while not has_grown do
          coroutine.resume(restless, "early")
          nursery.yield()
        end
        while waited == 0 do nursery.wait(0.001) end
        print(waited >= 0.05)
        """
      When I run `neoc --allow nursery main.luau`
      Then it prints a line containing "pear tree	plum tree"
      And it prints a line containing "fig tree"
      And it prints a line containing "true"
      And it exits with status 0

    Scenario: An error after a wait is still the result of the script
      Given a file `main.luau` containing:
        """
        local nursery = require("./nursery")
        print(nursery.grow("pear", 1))
        nursery.yield()
        error("frost")
        """
      When I run `neoc --allow nursery main.luau`
      Then stdout is "pear tree"
      And stderr contains "main.luau:4: frost"
      And it exits with status 1

    Scenario: Where a script cannot wait, nothing is started
      Given a file `main.luau` containing:
        """
        local nursery = require("./nursery")
        local native = require("./nursery/native")
        for _, wait in { function() nursery.grow("pear", 1) end, nursery.yield } do
          local ok, problem = pcall(table.sort, { 2, 1 }, function() wait() return false end)
          print(ok, string.match(problem, "attempt to yield"), native.running())
        end
        print(nursery.wait(0.05) >= 0.05)
        """
      When I run `neoc --allow nursery main.luau`
      Then stdout is:
        """
        false	attempt to yield	0
        false	attempt to yield	0
        true
        """

    Scenario: What a module has started ends with it if it fails to load in another VM
      Given a file `kitchen.luau` containing:
        """
        local nursery = require("./nursery")
        nursery.spawn(nursery.grow, "pear", 600000)
        error("burnt")
        """
      And a file `main.luau` containing:
        """
        local nursery = require("./nursery")
        local native = require("./nursery/native")
        print((pcall(function() nursery.create_vm("./kitchen") end)))
        while native.running() > 0 do nursery.wait(0.001) end
        print(native.canceled())
        """
      When I run `neoc --allow nursery main.luau`
      Then stdout is:
        """
        false
        1
        """
      And it finishes within 5000 ms

    Scenario: A module runs in another VM, with state of its own
      The function is the one of `neoc`, so the path starts at the file of the script, and not in the folder of the package.

      Given a file `basket.luau` containing:
        """
        return { count = 0 }
        """
      And a file `kitchen.luau` containing:
        """
        local nursery = require("./nursery")
        local basket = require("./basket")
        return {
          grow = function(name: string)
            basket.count += 1
            return nursery.grow(name, 1), basket.count
          end,
        }
        """
      And a file `main.luau` containing:
        """
        local nursery = require("./nursery")
        local basket = require("./basket")
        basket.count = 10
        local kitchen = nursery.create_vm("./kitchen")
        nursery.spawn(function()
          print(kitchen.grow("plum"))
        end)
        print(nursery.grow("pear", 1), basket.count)
        """
      When I run `neoc --allow nursery main.luau`
      Then it prints a line containing "plum tree	1"
      And it prints a line containing "pear tree	10"
      And it exits with status 0

    Scenario: A module in another VM loads only what the script is allowed
      Given the folder `pears` has the native module
      And a file `kitchen.luau` containing:
        """
        require("./pears/native")
        return {}
        """
      And a file `main.luau` containing:
        """
        require("./nursery").create_vm("./kitchen")
        """
      When I run `neoc --allow nursery main.luau`
      Then it exits with status 1
      And stderr contains "permission denied for module `pears`"

    Scenario: A function stops early once the module that waited for it has failed
      The module fails while `create_vm` loads it, so nobody waits for what it has started. Without a word from `neoc`, `tend` would
      go on for ten minutes.

      Given a file `kitchen.luau` containing:
        """
        local nursery = require("./nursery")
        local native = require("./nursery/native")
        nursery.spawn(nursery.tend, 600000)
        -- A module cannot wait while it loads.
        while native.tending() == 0 do end
        error("burnt")
        """
      And a file `main.luau` containing:
        """
        local nursery = require("./nursery")
        local native = require("./nursery/native")
        print((pcall(function() nursery.create_vm("./kitchen") end)))
        while native.tending() > 0 do nursery.wait(0.001) end
        print(native.abandoned())
        """
      When I run `neoc --allow nursery main.luau`
      Then stdout is:
        """
        false
        1
        """

    Scenario: A function goes on if the script only closes the coroutine that waits for it
      Given a file `main.luau` containing:
        """
        local nursery = require("./nursery")
        local native = require("./nursery/native")
        coroutine.close(nursery.spawn(nursery.tend, 50))
        while native.tended() + native.abandoned() == 0 do nursery.wait(0.001) end
        print(native.tended(), native.abandoned())
        """
      When I run `neoc --allow nursery main.luau`
      Then stdout is:
        """
        1	0
        """

    Scenario: A module that fails to load in another VM is an error of the script
      Given a file `kitchen.luau` containing:
        """
        error("burnt")
        """
      And a file `main.luau` containing:
        """
        local nursery = require("./nursery")
        -- In a function of its own: `pcall` alone has no file for the path to start at.
        local ok, problem = pcall(function()
          nursery.create_vm("./kitchen")
        end)
        print(ok, string.match(problem, "kitchen.luau:1: burnt"))
        print(nursery.grow("pear", 1))
        """
      When I run `neoc --allow nursery main.luau`
      Then stdout is:
        """
        false	kitchen.luau:1: burnt
        pear tree
        """

    Scenario: A package compiles and runs source
      Given a file `main.luau` containing:
        """
        local nursery = require("./nursery")
        print(nursery.run_source("greeting", "local name = ... return `hello {name}`", "pear"))
        local ok, problem = pcall(nursery.run_source, "wrong", "return (")
        print(ok, problem)
        """
      When I run `neoc --allow nursery main.luau`
      Then it prints a line containing "hello pear"
      And it prints a line containing "false	wrong:1: Expected identifier when parsing expression, got <eof>"

    Scenario: A package looks at the syntax of a source
      Given a file `main.luau` containing:
        """
        local nursery = require("./nursery")
        local tree = nursery.parse("local pears = 3 -- ripe")
        print(tree.root.statements[1].tag, table.isfrozen(tree))
        local sum = nursery.parse_expr("1 + 2")
        local place = nursery.create_span({ beginLine = 2, beginColumn = 1, endLine = 2, endColumn = 4 })
        print(sum.tag, sum.location < place, place < sum.location)
        print((pcall(nursery.parse, "local =")))
        """
      When I run `neoc --allow nursery main.luau`
      Then stdout is:
        """
        local	true
        binary	true	false
        false
        """

    Scenario: A package resumes a coroutine, but no function
      Given a file `main.luau` containing:
        """
        local nursery = require("./nursery")
        local routine = coroutine.create(function(name)
          print(name)
          nursery.defer_self()
          print("its next turn")
        end)
        print(nursery.resume(routine, "pear") == routine)
        print((pcall(nursery.resume, print)))
        """
      When I run `neoc --allow nursery main.luau`
      Then stdout is:
        """
        pear
        true
        false
        its next turn
        """

    Scenario: A package finds a module and its types
      Given a file `fruit.luau` containing:
        """
        --!strict
        return 3
        """
      And a file `main.luau` containing:
        """
        local nursery = require("./nursery")
        print(nursery.resolve_module("./fruit", "@./main.luau"))
        print(nursery.type_of_module("fruit.luau").head[1].tag)
        print(nursery.type_of_module("plums.luau"))
        """
      When I run `neoc --allow nursery main.luau`
      Then it prints a line containing "fruit.luau"
      And it prints a line containing "number"
      And it prints a line containing "nil"

    Scenario: Without the permission for the module there is none of it
      Given a file `main.luau` containing:
        """
        require("./nursery")
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "permission denied for module `nursery`"

    Scenario: The package adds no name that a script can require, and no global
      Given a file `main.luau` containing:
        """
        require("./nursery")
        print((pcall(require, "@nursery")), (pcall(require, "@neoc/nursery")), (pcall(require, "./nursery/neoc")))
        print(spawn, wait, create_vm, neoc)
        """
      When I run `neoc --allow nursery main.luau`
      Then stdout is:
        """
        false	false	false
        nil	nil	nil	nil
        """

  Rule: A module can get the arguments of the script

    `script_arguments` is a function of `neoc`'s own, which a package brings as any other: the script's name as I gave it to `neoc`, and what I
    wrote behind it, byte for byte. Each call gives a new list, and a VM of `create_vm` gets the same texts.

    Background:
      Given the folder `satchel` has the example `satchel`, with this function:
        """
        mod { script_arguments }    // of neoc
        """

    Scenario: The module gets the script and what is behind it, and none of the flags
      Given a file `main.luau` containing:
        """
        local satchel = require("./satchel/native")
        print(table.concat(satchel.script_arguments(), "|"))
        """
      When I run `neoc --allow satchel main.luau pears --allow plums`
      Then stdout is "main.luau|pears|--allow|plums"

  Rule: A package shares the program with the script

    A package can name four more functions of `neoc`: to write out what has been printed, to end the program, to read what comes in, and to say
    that another program is about to get the input. So what it writes comes in order, it ends the script without losing output, and it reads
    without taking the answer to a question of `neoc`. While it reads, `neoc` does not ask, and refuses as it does while the script reads.
    Once it has said that another program gets the input, `neoc` asks nothing for the rest of the run, so that program gets no answer. A library
    with output of its own on the way can say how to write it out, which `neoc` asks of it before the end and before a question, and waits for
    2 seconds at most.
    What a library keeps open for a VM is closed before `neoc` waits for anything: its objects are freed when the script ends, and on `exit` it can
    say how to let go of the rest.

    Limit: a library that reads stdin by itself, or that starts a program with the same stdin without saying so, is not seen.

    Background:
      Given the folder `ledger` has the example `ledger` as a package, with this in it:
        """
        -- init.luau, which builds on what follows
        function say(line)                  // `neoc.flush_output()`, and then `native.say(line)`
        function queue(line)                // the same with `native.queue(line)`
        function start(command)             // `neoc.share_input()`, `neoc.flush_output()`, and then `native.start(command)`
        hold, hang                          // those of `native`, as they are
        flush_output, exit, read_input, share_input // those of `native.neoc`, as they are

        -- native, the library, with a flush hook
        mod neoc { flush_output, exit, read_input, share_input }    // of neoc
        fn say(line: &str)                             // writes to stdout at once
        fn queue(line: &str)                           // a thread of the library writes it
        fn hold(milliseconds: u32)                     // that thread writes nothing for so long
        fn hang()                                      // from now on, the flush hook never returns
        fn start(command: &str)                        // runs it in the shell, with the same stdin
        """
      And the folder `journal` has the example `ledger` as a package, with this in it:
        """
        -- another library, with the same functions
        """

    Scenario: What a script prints and what the package writes come in order
      Given a file `main.luau` containing:
        """
        local ledger = require("./ledger")
        print("apples")
        ledger.say("pears")
        print("plums")
        """
      When I run `neoc --allow ledger main.luau`
      Then stdout is:
        """
        apples
        pears
        plums
        """

    Scenario: A package ends the script without losing output
      Given a file `main.luau` containing:
        """
        local ledger, journal = require("./ledger"), require("./journal")
        journal.hold(60000)
        print("apples")
        journal.queue("pears")
        ledger.exit(7)
        print("never")
        """
      When I run `neoc --allow ledger,journal main.luau`
      Then it exits with status 7
      And stdout is:
        """
        apples
        pears
        """

    Scenario: What a library still has on the way gets out when the script ends
      Given a file `main.luau` containing:
        """
        local ledger = require("./ledger")
        ledger.hold(60000)
        ledger.queue("pears")
        print("apples")
        """
      When I run `neoc --allow ledger main.luau`
      Then stdout is:
        """
        apples
        pears
        """

    Scenario: A library that does not write out does not hold up the end
      Given a file `main.luau` containing:
        """
        local ledger, journal = require("./ledger"), require("./journal")
        ledger.hang()
        journal.hold(60000)
        journal.queue("pears")
        ledger.exit(3)
        """
      When I run `neoc --allow ledger,journal main.luau`
      Then it exits with status 3
      And stdout is "pears"

    Scenario: What a package has open is closed when another package ends the script
      Given the folder `sluice` has the example `sluice` as a package, with this in it:
        """
        -- init.luau, which builds on `native`, a library with a flush hook and a release hook
        function open(): Gate            // a pipe, whose writing end the gate keeps
        function report(number: number)  // a thread of the library reads that gate to its end, and writes what came
        function drain(number): string   // the same for another VM, which gets it back
        """
      And a file `main.luau` containing:
        """
        local ledger, sluice = require("./ledger"), require("./sluice")
        print("apples")
        local gate = sluice.open()
        gate:write("pears")
        sluice.report(gate:number())
        ledger.exit(7)
        """
      When I run `neoc --allow ledger,sluice main.luau`
      Then it exits with status 7
      And stdout is:
        """
        apples
        drained: pears
        """

    Scenario: What a package has open is closed before the script waits for other VMs
      Given the folder `nursery` has the example `nursery` as a package
      And the folder `sluice` has the example `sluice` as a package, with this in it:
        """
        -- as above
        """
      And a file `main.luau` containing:
        """
        KEPT = require("./sluice").open()  -- a global is not collected before the end
        KEPT:write("pears")
        require("./nursery").create_vm("./other").start(KEPT:number())
        print("apples")
        """
      And a file `other.luau` containing:
        """
        local task = require("./nursery")
        local sluice = require("./sluice")
        return {
          start = function(number: number)
            task.spawn(function() print(sluice.drain(number)) end)
          end,
        }
        """
      When I run `neoc -A main.luau`
      Then stdout is:
        """
        apples
        pears
        """

    Scenario: A package reads what comes in while the script goes on
      Given the folder `nursery` has the example `nursery` as a package
      And a file `main.luau` containing:
        """
        local task = require("./nursery")
        local ledger = require("./ledger")
        task.spawn(function()
          while true do
            local part = ledger.read_input()
            if part == nil then
              break
            end
            print((part:gsub("\n$", "")))
          end
          print("no more")
        end)
        print("meanwhile")
        """
      When I run `neoc --allow ledger,nursery main.luau` with this input:
        """
        apples
        pears
        """
      Then stdout is:
        """
        meanwhile
        apples
        pears
        no more
        """

    Scenario: A package that says that another program gets the input can still read it
      Given a file `main.luau` containing:
        """
        local ledger = require("./ledger")
        ledger.share_input()
        local part = assert(ledger.read_input())
        print((part:gsub("\n$", "")))
        """
      When I run `neoc --allow ledger main.luau` with this input:
        """
        apples
        """
      Then stdout is "apples"

    Scenario: A program that a package starts gets the input of the script
      Given a file `main.luau` containing:
        """
        local ledger = require("./ledger")
        print("apples")
        ledger.start("echo pears")
        print("plums")
        """
      When I run `neoc --allow ledger main.luau`
      Then stdout is:
        """
        apples
        pears
        plums
        """

  Rule: A script loads only the native modules that I allow

    Scenario Outline: A refusal names the module and where it is from
      Given the folder `<folder>` has the native module
      And a file `main.luau` containing:
        """
        require("./<folder>/native")
        """
      When I run `neoc <arguments> main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:1: permission denied for module `<name>` from <origin>. "
      And stderr contains "<how to allow it>"

      Examples:
        | folder                                                 | arguments                   | name       | origin                      | how to allow it                       |
        | pears                                                  | --no-native                 | pears      | pears/native.luau           | --allow pears                         |
        | pears                                                  | --allow @neoc/stdio,plums   | pears      | pears/native.luau           | --allow pears                         |
        | neoc_packages/github.com/example/pears@v1.2.0/pears    | --allow plums               | pears      | neoc_packages/github.com/example/pears@v1.2.0/pears/native.luau | --allow pears                         |
        | my pears                                               | --allow pears               | my pears   | my pears/native.luau        | rename its folder, or allow everything with -A |
        | -pears                                                 | --allow pears               | -pears     | -pears/native.luau          | --allow=-pears                        |

    Scenario: A module is allowed by a name that starts like a flag
      Given the folder `-pears` has the native module
      And a file `main.luau` containing:
        """
        print(require("./-pears/native").count())
        """
      When I run `neoc --allow=-pears main.luau`
      Then stdout is "3"

    Scenario: Spaces around a name in `NEOC_ALLOW` do not matter
      Given a file `main.luau` containing:
        """
        print(require("./pears/native").count())
        """
      And the environment variable `NEOC_ALLOW` is " plums , pears "
      When I run `neoc main.luau`
      Then stdout is "3"

    Scenario: A native module cannot have a name like those of neoc
      Or else its permission could be taken for the one that neoc has for `@neoc/stdio`.

      Given the folder `@neoc` has the native module
      And a file `main.luau` containing:
        """
        require("./@neoc/native")
        """
      When I run `neoc --allow @neoc/stdio main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:1: could not load the native module './@neoc/native.luau': its folder is called `@neoc`, and only neoc's own modules have names with an `@` in front"

    Scenario: A folder beside a package is not a version of it
      Given the folder `neoc_packages/github.com/example/pears@v1.2.0/pears` has the native module
      And the folder `neoc_packages/github.com/example/pears` has the native module
      And a file `main.luau` containing:
        """
        require("./neoc_packages/github.com/example/pears@v1.2.0/pears/native")
        require("./neoc_packages/github.com/example/pears/native")
        """
      When I run `neoc --allow pears main.luau`
      Then it exits with status 1
      And stderr contains "there is another native module `pears` already"

    Scenario: Another folder inside a package is not the package
      Given the folder `neoc_packages/github.com/example/pears@v1.2.0/plums` has the native module
      And the folder `neoc_packages/github.com/example/pears@v2.0.0/plums` has the native module
      And a file `main.luau` containing:
        """
        require("./neoc_packages/github.com/example/pears@v1.2.0/plums/native")
        require("./neoc_packages/github.com/example/pears@v2.0.0/plums/native")
        """
      When I run `neoc --allow plums main.luau`
      Then it exits with status 1
      And stderr contains "there is another native module `plums` already"

    Scenario: Each version of a package says where it is from
      Given the folder `neoc_packages/github.com/example/pears@v1.2.0/pears` has the native module
      And the folder `neoc_packages/github.com/example/pears@v2.0.0/pears` has the native module
      And a file `main.luau` containing:
        """
        pcall(require, "./neoc_packages/github.com/example/pears@v1.2.0/pears/native")
        require("./neoc_packages/github.com/example/pears@v2.0.0/pears/native")
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "permission denied for module `pears` from neoc_packages/github.com/example/pears@v2.0.0/pears/native.luau"

    Scenario: What I have not allowed is not even opened
      Given a file `plums/native.luau` containing:
        """
        return nil
        """
      And the library `plums/native` is damaged
      And a file `main.luau` containing:
        """
        require("./plums/native")
        """
      When I run `neoc main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:1: permission denied for module `plums`"

    Scenario Outline: One name does not allow two modules
      Given the folder `other/pears` has the native module
      And a file `main.luau` containing:
        """
        require("./pears/native")
        require("./other/pears/native")
        """
      When I run `neoc <arguments> main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:2: could not load the native module './other/pears/native.luau': there is another native module `pears` already, from pears/native.luau"

      Examples:
        | arguments     |
        | --allow pears |
        | -A            |

    Scenario: The same package in two projects is two modules
      Given the folder `neoc_packages/github.com/example/pears@v1.2.0/pears` has the native module
      And the folder `plums/neoc_packages/github.com/example/pears@v1.2.0/pears` has the native module
      And a file `main.luau` containing:
        """
        require("./neoc_packages/github.com/example/pears@v1.2.0/pears/native")
        require("./plums/neoc_packages/github.com/example/pears@v1.2.0/pears/native")
        """
      When I run `neoc --allow pears main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:2: "
      And stderr contains "there is another native module `pears` already"

    Scenario: Another VM cannot bring in a second module by the same name
      Given the folder `nursery` has the example `nursery` as a package
      And the folder `other/pears` has the native module
      And a file `main.luau` containing:
        """
        require("./pears/native")
        require("./nursery").create_vm("./other/pears/native")
        """
      When I run `neoc --allow pears,nursery main.luau`
      Then it exits with status 1
      And stderr contains "there is another native module `pears` already, from pears/native.luau"

    Scenario: Two versions of a package have one permission
      Given the folder `neoc_packages/github.com/example/pears@v1.2.0/pears` has the native module
      And the folder `neoc_packages/github.com/example/pears@v2.0.0/pears` has the native module
      And a file `main.luau` containing:
        """
        local old = require("./neoc_packages/github.com/example/pears@v1.2.0/pears/native")
        local new = require("./neoc_packages/github.com/example/pears@v2.0.0/pears/native")
        print(old.count() + new.count())
        """
      When I run `neoc --allow pears main.luau`
      Then stdout is "6"
