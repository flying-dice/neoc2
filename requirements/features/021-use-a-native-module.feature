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

  Scenario: Several VMs share a library
    Given a file `main.luau` containing:
      """
      local pears = require("./pears/native")
      local others = require("@lute/vm").create("./pears/native")
      pears.visit()
      print(others.visit())
      """
    When I run `neoc --allow pears main.luau`
    Then stdout is "2"

  Rule: A function that takes long does not hold up the script

    The module says which functions these are. To the script they look like any other: the coroutine that calls one gets the result when it is there, and
    the others go on. What the function does meanwhile, such as a search on all cores, stays inside of the module.

    Up to 512 of them run at the same time, for all VMs of a script together, and more wait for their turn. A script ends only once they have returned, also if it closes the
    coroutine that called one, as with every call that waits. If a limit or `exit` ends it before, one that has not started yet is not called any
    more. The end of `neoc` ends all of them wherever they are.

    A script can call one only where it can wait. That is not in a metamethod such as `__index`, or in a function for `table.sort` or `string.gsub`, where it does not run.
    If a module calls one while it loads, `require` fails, as for all that waits. As in Lute, the call and the rest of the module still run.

    Background:
      Given these functions of the module can take long:
        """
        fn meet(name: &str) -> Option<&str>           // returns the name once two calls are in it, or `None` after 10 seconds
        fn ripen(milliseconds: u32)                   // returns after this time
        fn sell_later(count: u32) -> Result<u32, SoldOut>
        fn broken_later()                             // panics with "a bug"
        """

    Scenario: Others have their turn meanwhile
      Given a file `main.luau` containing:
        """
        local task = require("@lute/task")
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
      When I run `neoc --allow pears main.luau`
      Then stdout is "true"

    Scenario: Several run at the same time
      Given a file `main.luau` containing:
        """
        local task = require("@lute/task")
        local pears = require("./pears/native")
        for _, name in { "Conference", "Williams" } do
          task.spawn(function() print(pears.meet(name)) end)
        end
        """
      When I run `neoc --allow pears main.luau`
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
      Given a file `main.luau` containing:
        """
        local task = require("@lute/task")
        local pears = require("./pears/native")
        task.spawn(pears.ripen, 60000)
        task.wait(0.05)
        require("@rust/std").process.exit(0)
        """
      When I run `neoc --allow pears,@rust/std/process main.luau`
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

  @next
  Rule: A module can hand over objects with methods

    It follows the decision "Let native modules hand over objects".

    Background:
      Given the folder `shelf` has the native module with this type and these functions:
        """
        struct Shelf                                      // tells `freed` when it is freed
        fn open() -> Shelf
        fn freed() -> u32                                 // how many shelves were freed
        impl Shelf {
            fn put(&mut self, fruit: &str)
            fn count(&self) -> u32
            fn pour(&mut self, other: Shelf)
            fn close(self) -> Result<(), StillFull>       // fails if there is fruit on it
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
        print(shelf.freed())
        """
      When I run `neoc --allow shelf main.luau`
      Then stdout is:
        """
        1	0
        false	main.luau:5: the shelf is still full
        1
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
      Then stdout contains "<error>"
      And stdout contains "1	0"

      Examples:
        | use              | error                              |
        | other:count()    | the Shelf is gone, 'close' took it |
        | other:close()    | the Shelf is gone, 'close' took it |
        | mine:pour(other) | the Shelf is gone, 'close' took it |
        | mine:pour(mine)  | this call uses the Shelf already   |
        | mine:pour({})    | invalid argument #2 to 'pour'      |
        | mine:put()       | missing argument #2 to 'put'       |

    Scenario: The end of the script frees what it has left, once
      Given a library whose objects write a line when they are freed
      When a script makes three of them, closes one, and ends
      Then there are three lines

    Scenario Outline: An object is there until the call that uses it is over
      Given a library with a function that <use> an object, and takes a while
      When <event> meanwhile
      Then the function gets to its end with the object
      And the object is freed once, after that

      Examples:
        | use               | event                                          |
        | changes           | the time of the only request that has it is up |
        | returns a text in | the time of the only request that has it is up |
        | changes           | the time of the script is up                   |

    Scenario: A text that points into an object is whole, also if the collector comes before the script has it
      Given a library with a function that returns a text in its object
      When a script calls it on an object that nothing else has, and Luau collects at each step
      Then the script gets the whole text

    Scenario: One call can read an object twice
      Given a library with a function that reads two objects
      When a script passes it one object for both
      Then that is no error

    Scenario: A module that panics when its objects are freed ends neither the script nor neoc
      Given a library whose objects panic when they are freed
      When a script makes one and forgets it
      Then the script goes on

    Scenario Outline: Old and new versions fit together, or say why not
      Given a library that has <symbols>, and <content>
      When <version> of `neoc` loads it
      Then <outcome>

      Examples:
        | symbols | content                                         | version            | outcome                                                                |
        | v1      | functions                                       | this version       | its functions work                                                     |
        | both    | functions                                       | the version before | its functions work                                                     |
        | both    | a function `open` for an object                 | this version       | its objects work                                                       |
        | both    | a function `open` for an object                 | the version before | the error contains "'open' needs a newer version of neoc"              |
        | v2      | a function `open` with a flag that nobody knows | this version       | the error contains "'open' needs a newer version of neoc"              |
        | neither | functions                                       | this version       | the error contains "made for another version of neoc, or is no module" |

    Scenario Outline: Functions on other threads cannot have objects
      Given a library with a function on another thread that <use> an object
      When this version of `neoc` loads it
      Then the error names the function, and says that objects stay on the thread of the script

      Examples:
        | use     |
        | reads   |
        | changes |
        | takes   |
        | returns |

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
        | pears                                                  | --allow @lute/fs,@rust/std  | pears      | pears/native.luau           | --allow pears                         |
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
      Or else its permission could be taken for one that covers `@lute/fs` too.

      Given the folder `@lute` has the native module
      And a file `main.luau` containing:
        """
        require("./@lute/native")
        """
      When I run `neoc --allow @lute/fs main.luau`
      Then it exits with status 1
      And stderr contains "main.luau:1: could not load the native module './@lute/native.luau': its folder is called `@lute`, and only neoc's own modules have names with an `@` in front"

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
      Given the folder `other/pears` has the native module
      And a file `main.luau` containing:
        """
        require("./pears/native")
        require("@lute/vm").create("./other/pears/native")
        """
      When I run `neoc --allow pears main.luau`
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
