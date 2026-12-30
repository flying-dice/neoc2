Feature: Keep a script within limits
  As a Rust developer
  I want to limit the time and memory of a script that my program runs
  So that one script cannot hold up my program, or take the memory of everything beside it

  There is no limit unless the program sets one, but for Luau's parser and compiler, see below. The `neoc` command line sets none.

  Time is what a clock on the wall shows, for one run of a script, also while the script waits. Memory is what the VM holds while a
  script runs, with what scripts have made and Luau's own libraries. What Luau's parser, compiler and type checker take for a script that calls them
  through a package counts too, until they are done. What a script no longer uses counts until it is collected, so a limit needs
  room above what a script keeps. `decisions/2026-12-25-stop-a-script-at-its-limits.md` has figures.

  Luau's parser, compiler and type checker get at most 1 GiB for the scripts of one thread, also without a limit. More is the error `not enough memory`, which
  a script can catch. If the program has set a smaller limit for the memory of the script, that one comes first and stops the script for good.

  A script that goes over a limit that the program has set stops for good at its next loop turn, call or return. The time starts with the run. When it is up, a thread that
  watches it stops the script, so the script can go on for as long as the operating system takes to wake that thread.
  It gets no time to clean up, while destructors in Rust run. No function starts for it any more, neither a Rust function, nor one of Luau's own, nor one of
  the script, also not as an error handler, a metamethod or what `coroutine.finally` has left. What already runs goes on to its next loop turn, call or
  return. Luau's compiler turns some calls of its own library, such as `rawset`, into instructions that are no call, and a running function can still do
  these until then. A script that ends by itself, but after its time, has failed too.

  A server runs one script for many requests, so it sets a time for each request instead of one for the whole run. A Luau file of the program starts each request with
  a function to call if that takes too long, and how long the request has waited already. The time includes waiting, also before that. A request that takes longer is stopped, busy or not,
  with all coroutines it has made, and everything else goes on.
  Those coroutines hold nothing any more then, also if the script keeps them. What the script has put elsewhere itself stays.
  A request is over when its function has returned. What it has left running then is background work, as is what never was in a request: that may wait for as long as it
  likes, but it is stopped if it is busy for longer than the same time without a wait. While one request is busy, the others of the same VM have to wait, and their time goes on.
  The memory limit is for the whole VM: whoever needs too much, all requests end with the script.

  This does not make a hostile script safe to run. The time limit does not stop these, but the script fails after them if they took too long:
  - a Rust function, or one of Luau's own, until it returns. To find a long text in a longer one with `string.find(text, long, 1, true)` can take
    many seconds
  - compiling the script and its native code, so a program should limit the size of the source
  - a `.config.luau` beside the script, which has up to 2 seconds of its own

  Arguments of a native function that runs on another thread are copied, and the copies count until it returns. If there is no room for them,
  the call is an error that the script can catch, because it can wait for other calls and try again.

  The memory limit does not count these:
  - what a Rust function holds in memory of its own
  - what it takes to compile the script itself, and its native code
  - a `.config.luau` beside the script, which runs in a VM of its own

  Scenario: A script that never ends is stopped
    Given a time limit of 100 ms
    And a file `main.luau` containing:
      """
      local turns = 0
      while true do
        turns += 1
      end
      """
    When I run the script
    Then it fails with "the script takes longer than its limit of 100ms"
    And stderr contains "main.luau:"

  Scenario Outline: A script cannot catch it and carry on
    Given a time limit of 100 ms
    When a script runs `<script>`
    Then it fails with "main.luau:1: the script takes longer than its limit of 100ms"
    And stdout is empty

    Examples:
      | script                                                                                      |
      | pcall(function() while true do end end) print("on")                                         |
      | while true do pcall(function() while true do end end) end                                   |
      | xpcall(function() while true do end end, function() while true do end end) print("on")      |
      | coroutine.resume(coroutine.create(function() while true do end end)) print("on")            |
      | xpcall(function() while true do end end, print)                                             |

  Scenario: A script that waits is stopped too
    Given the Rust function `async fn fetch(name: &str, milliseconds: u32) -> Result<String, LoadError>`
    And a time limit of 100 ms
    When a script runs `pcall(fetch, "a page", 60000) print("on")`
    Then it fails with "the script takes longer than its limit of 100ms"
    And stdout is empty

  Scenario: A task of a script is stopped too
    Given the Rust function `async fn fetch(name: &str, milliseconds: u32) -> Result<String, LoadError>`
    And a time limit of 100 ms
    When a script runs `coroutine.wrap(function() fetch("a page", 10) while true do end end)()`
    Then it fails with "main.luau:1: the script takes longer than its limit of 100ms"

  Scenario: A script that keeps more and more is stopped
    Given a memory limit of 16 MiB
    And a file `main.luau` containing:
      """
      local all = {}
      while true do
        pcall(table.insert, all, string.rep("x", 1000) .. #all)
      end
      """
    When I run the script
    Then it fails with "main.luau:3: the script needs more memory than its limit of 16 MiB"

  Scenario: One piece that is too large stops the script
    Given a memory limit of 16 MiB
    When a script runs `pcall(string.rep, "x", 1000000000) print("on")`
    Then it fails with "main.luau:1: the script needs more memory than its limit of 16 MiB"
    And stdout is empty

  Scenario: A script can replace texts again and again, for far more than the limit in all
    Given a memory limit of 16 MiB
    And a file `main.luau` containing:
      """
      local kept = {}
      for i = 1, 300000 do
        kept[i % 8000] = string.rep("x", 1000) .. i
      end
      print("done")
      """
    When I run the script
    Then it prints "done"

  Scenario Outline: The next script in the same VM runs as if nothing had happened
    Given a time limit of 200 ms
    And a memory limit of 16 MiB
    And a script that ran `<script>`
    When the same VM runs `local all = {} for i = 1, 8000 do all[i] = string.rep("x", 1000) .. i end print(#all)`
    Then it prints "8000"

    Examples:
      | script                                                                        |
      | while true do end                                                             |
      | own = {} while true do table.insert(own, string.rep("x", 1000) .. #own) end   |

  Scenario: A request that takes too long is stopped, and the others go on
    Given the Rust function `async fn fetch(name: &str, milliseconds: u32) -> Result<String, LoadError>`
    And a time limit of 200 ms for each request
    And a file `main.luau` containing:
      """
      local requests = require("@program/requests")
      local function answer(name, handler)
        requests.spawn(function()
          print(`{name}: {handler()}`)
        end, function(reason)
          print(`{name}: {reason}`)
        end)
      end

      answer("busy", function()
        while true do pcall(error) end
      end)
      answer("waiting", function()
        return fetch("a page", 60000)
      end)
      answer("quick", function()
        return fetch("tea", 10)
      end)
      """
    When I run the script
    Then stdout is:
      """
      busy: main.luau:11: the request takes longer than its limit of 200ms
      quick: fresh tea
      waiting: the request takes longer than its limit of 200ms
      """

  Scenario: A stopped request holds nothing, also if the script keeps its coroutine
    Given the Rust function `async fn fetch(name: &str, milliseconds: u32) -> Result<String, LoadError>`
    And a time limit of 200 ms for each request
    And a memory limit of 16 MiB
    And a file `main.luau` containing:
      """
      local requests = require("@program/requests")
      local kept = {}
      local function answer()
        requests.spawn(function()
          table.insert(kept, coroutine.running())
          local page = buffer.create(4 * 1024 * 1024)
          while buffer.len(page) > 0 do end
        end, function()
          if #kept < 6 then
            answer()
          else
            print(`{#kept} stopped`)
          end
        end)
      end
      answer()
      """
    When I run the script
    Then it prints "6 stopped"

  Scenario: Work outside of a request may wait for longer, but not be busy
    Given the Rust function `async fn fetch(name: &str, milliseconds: u32) -> Result<String, LoadError>`
    And a time limit of 100 ms for each request
    When a script runs `coroutine.wrap(function() fetch("a page", 300) print("waited") end)() while true do end`
    Then it prints "waited"
    And stderr contains "main.luau:1: a task was busy for longer than its limit of 100ms"
