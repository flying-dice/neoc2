Feature: Run my Lute project
  As a Lute user
  I want to run my project's scripts with neoc, without changing them
  So that I can switch runtimes and keep my code

  The measure is Lute's own tests, at version 1.0.0. They run unchanged, with every module
  [allowed](017-decide-what-a-script-may-reach.feature). A test file moves up from `@next` once it passes, and never back.

  What is not built yet is never a function that does nothing. A module of `@lute` that is not built cannot be loaded, which is an error. If only a part
  of one is not built, that is `nil`, so a script can check for it there. A module of Lute's own `@std` cannot be loaded either if it
  loads one of `@lute` that is not built. Otherwise it has all its functions, and they raise an error when they need what is missing.

  `@lute/time` gives what it gives in Lute wherever C++ defines the result of Lute's steps, also where that is odd. Where C++ defines
  none, because a number has no room in an integer, it is the error `duration is too large`. On ARM64, the last digit of `toMicroseconds()` and
  `toMilliseconds()` can also differ for durations of more than 285 years, because the C++ compiler may round there once instead of twice.
  `cpus` of `@lute/system` is only on Linux yet, and an error elsewhere.
  `@lute/crypto` gives what it gives in Lute. `@lute/luau` gives the trees that it gives in Lute, and `resolveModule` finds what it finds there. `typeofModule` gives the types that it gives there, without running a module. The bytecode of `compile` is that of a newer Luau. Some
  sources are errors only here: one that is nested too deeply, because Lute crashes on it, and one with a whole number of 64 bits such as `1i`,
  because newer versions of Luau have none. The top of [`syntax.cpp`](../../crates/luau-sys/src/syntax.cpp) lists all differences, but for those of `resolveModule`, which are in
  [this file](../../crates/neoc-cli/tests/lute-1.0.0/luau-resolve-differences.txt), and of `typeofModule`, at the top of [`types.cpp`](../../crates/luau-sys/src/types.cpp).
  An error of `@lute` is a text, with the words of Lute wherever Lute has an error too, but for a few that
  [this file](../../crates/neoc-cli/tests/lute-1.0.0/luau-differences.txt) lists.

  `@lute/fs` gives what it gives in Lute. As there, a coroutine waits in each of its functions while others go on. So none can be called where Luau
  cannot wait: while a module loads, or in a metamethod. That is an error, but what was asked happens all the same, and in a metamethod its result goes to
  whatever the script waits for next. A script that catches such an error should not wait for anything afterwards.
  One thing is not as in Lute: a file whose coroutine was closed while it opened is closed too. In Lute it stays open, so whoever reads from a pipe that is open there waits for ever.

  Tests compare `@lute/time`, `@lute/crypto`, `@lute/process`, `@lute/fs`, and the trees, `resolveModule`, `typeofModule`, loaded sources and options of `compile` in `@lute/luau`, line by line, with
  [what Lute printed](../../crates/neoc-cli/tests/lute-1.0.0). `@lute/process` and `@lute/fs` only on Linux, because the system decides some of it, and `resolveModule` with links only on Unix.
  The files that end in `-differences.txt` there have every line that differs, with the reason. So whoever finds another difference adds a line to the script, and what Lute
  prints for it.

  Scenario Outline: Lute's own tests pass
    When I run Lute's test file `<file>`
    Then it exits with status 0
    And it prints a line containing "Failed: 0"

    Examples: Lute's libraries, with what they need of `@lute/process`, `@lute/system` and `@lute/task`
      | file                                  |
      | batteries/base64.test.luau            |
      | batteries/cli.test.luau               |
      | batteries/collections/deque.test.luau |
      | batteries/difftext.test.luau          |
      | batteries/toml.test.luau              |
      | lute/task.test.luau                   |
      | std/path/path.posix.test.luau         |
      | std/path/path.win32.test.luau         |
      | std/stringext.test.luau               |
      | std/tableext.test.luau                |

    Examples: `@lute/fs`
      | file                     |
      | batteries/glob.test.luau |
      | std/json.test.luau       |

    Examples: the rest of `@lute/process`, and `@lute/io`
      | file                  |
      | std/io.test.luau      |
      | std/process.test.luau |
      | std/test.test.luau    |

    Examples: `@lute/time`
      | file               |
      | std/time.test.luau |

    Examples: `@lute/crypto`
      | file                  |
      | lute/crypto.test.luau |

    Examples: `@lute/fs`
      | file              |
      | std/fs.test.luau  |

    Examples: `@lute/vm`
      | file              |
      | lute/vm.test.luau |

    Examples: `@lute/luau`
      | file                         |
      | std/syntax/parser.test.luau  |
      | std/syntax/printer.test.luau |
      | std/syntax/query.test.luau   |
      | std/syntax/utils.test.luau   |
      | std/luau.test.luau           |

    @next
    Examples: `@lute/net`
      | file                |
      | lute/net.test.luau  |
      | std/net.test.luau   |

  Scenario: A script writes, reads and lists files
    Given a file `main.luau` containing:
      """
      local fs = require("@std/fs")
      fs.createDirectory("shop/fruit", { makeParents = true })
      fs.writeStringToFile("shop/prices", "pears\0\xff")
      print(fs.readFileToString("shop/prices") == "pears\0\xff")
      for _, entry in fs.listDirectory("shop") do print(entry.name, entry.type) end
      fs.removeDirectory("shop", { recursive = true })
      print(fs.exists("shop"))
      """
    When I run `neoc --allow @lute/fs,@lute/process,@lute/system main.luau`
    Then stdout is:
      """
      true
      fruit	dir
      prices	file
      false
      """

  Scenario: A script can tell why a file does not open
    Given a file `main.luau` containing:
      """
      print(pcall(require("@lute/fs").open, "shop"))
      """
    When I run `neoc --allow @lute/fs main.luau`
    Then stdout is "false	Error opening file shop: no such file or directory"

  Scenario: A script sees what computer it is on
    Given a file `main.luau` containing:
      """
      local system = require("@lute/system")
      print(system.hostName() ~= "", system.uptime() > 0, system.threadCount() > 0)
      -- In units of 2^20 bytes, whatever Lute's documentation says.
      print(system.totalMemory() > system.freeMemory(), system.freeMemory() > 1, system.totalMemory() < 2 ^ 30)
      if system.os == "Linux" then
          local cpus = system.cpus()
          print(#cpus > 0, cpus[1].model ~= "", cpus[1].speed >= 0, cpus[1].times.idle > 0)
          for name in cpus[1].times do
              assert(table.find({ "user", "nice", "sys", "idle", "irq" }, name))
          end
      else
          print("true	true	true	true")
      end
      """
    When I run `neoc --allow @lute/system main.luau`
    Then stdout is:
      """
      true	true	true
      true	true	true
      true	true	true	true
      """

  Scenario: Others go on while a script waits for a file
    Given a file `main.luau` containing:
      """
      local fs, task = require("@lute/fs"), require("@lute/task")
      task.spawn(function()
        print("asks")
        print(fs.exists("main.luau"))
      end)
      print("goes on")
      """
    When I run `neoc --allow @lute/fs main.luau`
    Then stdout is:
      """
      asks
      goes on
      true
      """

  Scenario: A script cannot wait for a file where Luau cannot wait
    Given a file `main.luau` containing:
      """
      local fs = require("@lute/fs")
      local kinds = setmetatable({}, { __index = function(_, path) return fs.type(path) end })
      print(pcall(function() return kinds.shop end))
      print(select(2, pcall(require, "./prices")))
      """
    And a file `prices.luau` containing:
      """
      return { are_there = require("@lute/fs").exists("shop") }
      """
    When I run `neoc --allow @lute/fs main.luau`
    Then it prints a line containing "attempt to yield across metamethod/C-call boundary"
    And it prints a line containing "module can not yield"

  Scenario: What a script prints, writes and starts comes out in the order of the script
    Given a file `main.luau` containing:
      """
      local process = require("@lute/process")
      print("pears")
      require("@lute/io").write("and ", "plums\n")
      process.run({ process.execPath(), "child.luau" }, { stdio = "inherit" })
      print("closed")
      """
    And a file `child.luau` containing:
      """
      print("cherries")
      """
    When I run `neoc --allow @lute/io,@lute/process main.luau`
    Then stdout is:
      """
      pears
      and plums
      cherries
      closed
      """

  Scenario: What a waiting coroutine gets early does not change the result that comes later
    Given a file `main.luau` containing:
      """
      local process, io = require("@lute/process"), require("@lute/io")
      local waiting = coroutine.create(function()
        print(process.system("echo pears", { system = "/bin/sh" }))
        local result = coroutine.yield()
        print(result.stdout, result.ok)
        io.write("plums\n")
        print(coroutine.yield())
      end)
      coroutine.resume(waiting)
      coroutine.resume(waiting, "early")
      require("@lute/task").wait(0.5)
      coroutine.resume(waiting, "early too")
      """
    When I run `neoc --allow @lute/io,@lute/process main.luau`
    Then stdout is:
      """
      early
      pears
      	true
      plums
      early too
      """

  Scenario: A script that has removed its home folder gets the one of its user
    Given a file `main.luau` containing:
      """
      local process = require("@lute/process")
      print(process.homedir())
      process.env.HOME = nil
      print(process.homedir() == "/nowhere")
      """
    And the environment variable `HOME` is "/nowhere"
    When I run `neoc --allow @lute/process main.luau`
    Then stdout is:
      """
      /nowhere
      false
      """

  Scenario: A script that writes `nil` behind a text writes nothing
    Given a file `main.luau` containing:
      """
      require("@lute/io").write("pears", nil)
      """
    When I run `neoc --allow @lute/io main.luau`
    Then it fails with "main.luau:1: invalid argument #2 to 'write' (string expected, got nil)"
    And stdout is empty

  Scenario: The programs that a script starts see the environment that it has set
    Given a file `main.luau` containing:
      """
      local process = require("@lute/process")
      process.env.PEARS = "3"
      process.env.PLUMS = "4"
      process.env.CHERRIES = nil
      print(process.env.PEARS, process.env.CHERRIES)
      print(process.run({ process.execPath(), "--allow", "@lute/process", "child.luau" }, { env = { PLUMS = "5" } }).stdout)
      process.env.PEARS = nil
      print(process.env.PEARS)
      """
    And a file `child.luau` containing:
      """
      local env = require("@lute/process").env
      local found
      for name, value in env do
        -- Windows may keep `pears`, which is another variable elsewhere.
        if string.upper(name) == "PEARS" and value == env.PEARS then found = value end
      end
      print(env.PEARS, found, env.PLUMS)
      """
    When I run `neoc --allow @lute/process main.luau`
    Then stdout is:
      """
      3	nil
      3	3	5

      nil
      """

  Scenario: The home folder and the one for temporary files are those of the variables that a script has set
    Given a file `main.luau` containing:
      """
      local process, system = require("@lute/process"), require("@lute/system")
      local is_windows = system.os == "Windows_NT"
      process.env[if is_windows then "USERPROFILE" else "HOME"] = "/pears"
      process.env[if is_windows then "TMP" else "TMPDIR"] = "/plums/"
      print(process.homedir(), system.tmpdir())
      """
    When I run `neoc --allow @lute/process,@lute/system main.luau`
    Then stdout is "/pears	/plums"

  Scenario: A text for the system ends before its first zero byte, as in Lute
    Given a file `main.luau` containing:
      """
      local process = require("@lute/process")
      process.env.PEARS = "3\0 kg"
      print(process.env["PEARS\0"], process.system("exit 5\0 or not").exitcode)
      print(select(2, pcall(process.run, { "\0neoc" })))
      print(select(2, pcall(function() process.env["A=B"] = "1" end)))
      """
    When I run `neoc --allow @lute/process main.luau`
    Then stdout is:
      """
      3	5
      process.run requires a non-empty command as the first argument
      ./main.luau:5: Failed to set environment variable: invalid argument
      """

  Scenario: An empty option is none, and a number counts as its text, as in Lute
    Given a file `main.luau` containing:
      """
      local process, io = require("@lute/process"), require("@lute/io")
      local neoc = process.execPath()
      io.write(process.run({ neoc, "child.luau", 3 }, { cwd = "", stdio = "" }).stdout, 4, "\n")
      print(process.system("exit 5", { system = "" }).exitcode)
      print(select(2, pcall(io.write, "pears", nil)))
      print(select(2, pcall(process.system, {})))
      print(select(2, pcall(process.run, { neoc }, { system = {} })))
      """
    And a file `child.luau` containing:
      """
      require("@lute/io").write((require("@lute/process").args[2]))
      """
    And the environment variable `NEOC_ALLOW` is "@lute/io,@lute/process"
    When I run `neoc main.luau`
    Then stdout is:
      """
      34
      5
      invalid argument #2 to 'write' (string expected, got nil)
      invalid argument #1 to 'system' (string expected, got table)
      invalid argument #-1 to 'run' (string expected, got table)
      """

  Scenario: A program that does not start is an error at the line of the script
    Given a file `main.luau` containing:
      """
      print(pcall(function() require("@lute/process").run({ "./no such program" }) end))
      """
    When I run `neoc --allow @lute/process main.luau`
    Then stdout is "false	./main.luau:1: Failed to spawn process: no such file or directory"

  Scenario: A program runs to its end, even if the script no longer waits for it, as in Lute
    Given a file `main.luau` containing:
      """
      local process, task = require("@lute/process"), require("@lute/task")
      local buyer = task.spawn(function()
        process.run({ process.execPath(), "child.luau" }, { stdio = "inherit" })
        print("never")
      end)
      coroutine.close(buyer)
      """
    And a file `child.luau` containing:
      """
      require("@lute/task").wait(0.2)
      print("sold")
      """
    When I run `neoc --allow @lute/process main.luau`
    Then stdout is "sold"

  Scenario: A duration that Lute has no result for is an error at the line of the script
    Given a file `main.luau` containing:
      """
      local duration = require("@lute/time").duration
      local hour = duration.hours(1)
      print(select(2, pcall(function() return hour / 0 end)))
      print(select(2, pcall(function() return hour * math.huge end)))
      print(select(2, pcall(function() return duration.weeks(1e300) end)))
      print(select(2, pcall(function() return duration.create(0, 0) / 0 end)))
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      ./main.luau:3: duration is too large
      ./main.luau:4: duration is too large
      ./main.luau:5: duration is too large
      ./main.luau:6: duration is too large
      """

  Scenario: A duration has the digits that it has in Lute
    Given a file `main.luau` containing:
      """
      local duration = require("@lute/time").duration
      print(tostring(duration.seconds(1.2)), tostring(duration.milliseconds(1200)))
      print(tostring(duration.seconds("1.5")), tostring(duration.minutes("0x10")))
      print(duration.milliseconds(1000.3):subsecnanos(), duration.milliseconds(1e10 + 0.3):subsecnanos())
      print(tostring(duration.create(10000000, 1) * 1), tostring(duration.seconds(2 ^ 40)))
      print(tostring(duration.seconds(1) * 0.7), tostring(duration.seconds(3) / 2.5))
      print(tostring(duration.seconds(1) - duration.seconds(2.5)), tostring(duration.seconds(1) * -1))
      print(duration.microseconds(999999):subsecnanos(), duration.microseconds(1000000):subsecnanos(), duration.microseconds(1000001):subsecnanos())
      print(duration.create(8639999, 999999999):toDays())
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      1.199999999	1.200000000
      1.500000000	960.000000000
      300000	300000
      10000000.000000000	1099511627776.000000000
      0.700000000	1.200000000
      0.500000000	0.000000000
      999999000	1000000000	1000
      99
      """

  Scenario: The time between two instants is below 0 if the first one is earlier
    Given a file `main.luau` containing:
      """
      local time = require("@lute/time")
      local before = time.now()
      require("@lute/task").wait(0.01)
      local after = time.now()
      local ahead, back = after - before, before - after
      print(ahead:toSeconds() >= 0.01, back:toSeconds() == -ahead:toSeconds(), back:subsecnanos() == -ahead:subsecnanos())
      print(tostring(ahead + back), tostring(before - before))
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      true	true	true
      0.000000000	0.000000000
      """

  Scenario: A script can neither change a duration or an instant nor make one from other values
    Given a file `main.luau` containing:
      """
      local time = require("@lute/time")
      local second, now = time.duration.seconds(1), time.now()
      local function why(...) print((select(2, pcall(...)))) end
      print(typeof(second), typeof(now), getmetatable(now))
      why(table.clone, now)
      why(function() second.seconds = 2 end)
      why(time.since, setmetatable({}, { __type = "instant" }))
      why(time.since, newproxy())
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      duration	instant	The metatable is locked
      invalid argument #1 to 'clone' (table expected, got instant)
      ./main.luau:6: attempt to index duration with 'seconds'
      invalid argument #1 to 'since' (instant expected, got table)
      invalid argument #1 to 'since' (instant expected, got userdata)
      """

  Scenario: A task takes a hash function for no time, as in Lute
    Given a file `main.luau` containing:
      """
      local task = require("@lute/task")
      local md5 = require("@lute/crypto").hash.md5
      print(task.wait(md5) < 10)
      print(pcall(task.delay, md5, print))
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      true
      false	invalid type userdata passed into task.delay
      """

  Scenario: A script gets Lute's errors for wrong arguments of its durations
    Given a file `main.luau` containing:
      """
      local time = require("@lute/time")
      local second, now = time.duration.seconds(1), time.now()
      local function why(...) print((select(2, pcall(...)))) end
      why(function() return now - second end)
      why(function() return second + 1 end)
      why(function() return second < now end)
      why(time.since, second)
      why(second.toSeconds, now)
      print(second == now)
      why(time.duration.seconds)
      why(time.duration.seconds, "soon")
      why(time.duration.create, 1, nil)
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      ./main.luau:4: invalid argument #2 to 'Instant__sub' (instant expected, got duration)
      ./main.luau:5: invalid argument #2 to 'Duration__add' (duration expected, got number)
      ./main.luau:6: attempt to compare duration < instant
      invalid argument #1 to 'since' (instant expected, got duration)
      invalid argument #1 to 'Duration__toSeconds' (duration expected, got instant)
      false
      missing argument #1 to 'seconds' (number expected)
      invalid argument #1 to 'seconds' (number expected, got string)
      invalid argument #2 to 'create' (number expected, got nil)
      """

  Scenario: A script gets Lute's errors for wrong arguments of its secrets
    Given a file `main.luau` containing:
      """
      local crypto = require("@lute/crypto")
      local function why(...) print((select(2, pcall(...)))) end
      why(crypto.digest, crypto.hash.md5, "pears", "plums")
      why(crypto.digest, "md5", "pears")
      why(crypto.secretbox.seal, "pears", nil)
      why(crypto.secretbox.open, {})
      why(crypto.secretbox.open, { ciphertext = buffer.create(16), nonce = buffer.create(1) })
      why(crypto.secretbox.open, setmetatable({}, { __index = function(_, part) return if part == "key" then error("no key", 0) else nil end }))
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      digest: expected 2 arguments, but got 3
      invalid argument #1 to 'digest' (hash function expected, got string)
      invalid argument #2 to 'seal' (buffer expected, got nil)
      invalid argument #2 to 'open' (buffer expected, got nil)
      open: nonce buffer should be 24 bytes
      no key
      """

  Scenario Outline: A script can hash a text or a buffer
    Given a file `main.luau` containing:
      """
      local crypto = require("@lute/crypto")
      local digest = crypto.digest(crypto.hash.md5, <message>)
      print(buffer.len(digest), string.format("%08x", bit32.byteswap(buffer.readu32(digest, 0))))
      """
    When I run `neoc main.luau`
    Then stdout is "16	209b673e"

    Examples:
      | message                    |
      | "pears"                    |
      | buffer.fromstring("pears") |

  Scenario: A script can change the source of another one
    Given a file `main.luau` containing:
      """
      local parser = require("@std/syntax/parser")
      local printer = require("@std/syntax/printer")
      local query = require("@std/syntax/query")
      local utils = require("@std/syntax/utils")
      local file = parser.parse("-- today\nlocal price = 3 -- each\n")
      local numbers = query.findAllFromRoot(file, utils.isExprConstantNumber)
      print(printer.printFile(file, numbers:replace(function() return "4" end)))
      """
    When I run `neoc --allow @lute/fs,@lute/luau,@lute/system,@lute/process main.luau`
    Then stdout is:
      """
      -- today
      local price = 4 -- each

      """

  Scenario: A script can run source that it has as a text
    Given a file `main.luau` containing:
      """
      local luau = require("@std/luau")
      print(luau.load(luau.compile("return pears * 2"), "prices", { pears = 3 })())
      print(pcall(luau.load, luau.compile("return +"), "prices"))
      """
    When I run `neoc --allow @lute/fs,@lute/luau,@lute/process,@lute/system main.luau`
    Then stdout is:
      """
      6
      false	prices:1: Expected identifier when parsing expression, got '+'
      """

  Scenario: A script finds out which file another one would load
    Given a file `main.luau` containing:
      """
      local luau = require("@std/luau")
      local found = luau.resolveModule("./fruit/pears", require("@lute/process").cwd() .. "/main.luau")
      print(string.sub(found :: string, -#"/fruit/pears.luau"))
      """
    And a file `fruit/pears.luau` containing:
      """
      error("this does not run")
      """
    When I run `neoc --allow @lute/fs,@lute/luau,@lute/system,@lute/process main.luau`
    Then stdout is "/fruit/pears.luau"

  Scenario: A script finds out the type of what another one returns
    Given a file `main.luau` containing:
      """
      local luau = require("@std/luau")
      for name, property in luau.typeofModule("shop/pears.luau").head[1].properties do
        print(name, property.read.tag)
      end
      print(luau.typeofModule("shop/plums.luau"))
      """
    And a file `shop/pears.luau` containing:
      """
      --!strict
      return { price = require("./price") }
      """
    And a file `shop/price.luau` containing:
      """
      error("nobody runs this")
      return 3
      """
    When I run `neoc --allow @lute/fs,@lute/luau,@lute/system,@lute/process main.luau`
    Then stdout is:
      """
      price	number
      nil
      """

  Scenario: A module that a script requires is not there when its type is asked for
    Given a file `main.luau` containing:
      """
      local luau = require("@std/luau")
      print(luau.typeofModule("pears.luau").head[1].tag)
      """
    And a file `pears.luau` containing:
      """
      --!strict
      return require("./plums")
      """
    When I run `neoc --allow @lute/fs,@lute/luau,@lute/system,@lute/process main.luau`
    Then stdout is "any"
    And stderr contains "Failed to resolve require: could not resolve child component "plums""

  Scenario: The type of a module follows the configuration of its folder
    Given a file `main.luau` containing:
      """
      local luau = require("@std/luau")
      for _, folder in { "any", "json", "luau" } do
        print(folder, luau.typeofModule(`{folder}/pears.luau`).head[1].tag)
      end
      """
    And a file `any/pears.luau` containing:
      """
      local price = 3
      return price
      """
    And a file `json/pears.luau` containing:
      """
      local price = 3
      return price
      """
    # The aliases must not keep the language mode from counting.
    And a file `json/.luaurc` containing:
      """
      { "aliases": { "shop": "../shop" }, "languageMode": "strict" }
      """
    And a file `luau/pears.luau` containing:
      """
      local price = 3
      return price
      """
    And a file `luau/.config.luau` containing:
      """
      return { luau = { aliases = { shop = "../shop" }, languagemode = "strict" } }
      """
    When I run `neoc --allow @lute/fs,@lute/luau,@lute/system,@lute/process main.luau`
    Then stdout is:
      """
      any	any
      json	number
      luau	number
      """

  Scenario: The configuration of the folder where I run a script counts for a relative path too
    Given a file `main.luau` containing:
      """
      local luau = require("@std/luau")
      print(luau.typeofModule("pears.luau").head[1].tag, luau.typeofModule("shop/pears.luau").head[1].tag)
      """
    And a file `.luaurc` containing:
      """
      { "languageMode": "strict" }
      """
    And a file `pears.luau` containing:
      """
      local price = 3
      return price
      """
    And a file `shop/pears.luau` containing:
      """
      local price = 3
      return price
      """
    When I run `neoc --allow @lute/fs,@lute/luau,@lute/system,@lute/process main.luau`
    Then stdout is "number	number"

  Scenario: A script finds a file from a folder that is named like Lute's library
    Given a file `main.luau` containing:
      """
      local luau, cwd = require("@std/luau"), require("@lute/process").cwd()
      print(string.sub(luau.resolveModule("./json", "@std/main.luau") :: string, #cwd + 1))
      """
    And a file `@std/main.luau` containing:
      """
      """
    And a file `@std/json.luau` containing:
      """
      """
    When I run `neoc --allow @lute/fs,@lute/luau,@lute/system,@lute/process main.luau`
    Then stdout is "/@std/json.luau"

  Scenario: Lute's library is there without installing anything
    Given a file `main.luau` containing:
      """
      local json = require("@std/json")
      print(json.serialize({ pears = 3 }))
      """
    When I run `neoc main.luau`
    Then stdout is "{ "pears": 3}"

  Scenario: A script gets its arguments and the folder it was started in
    Given a file `the shop/main.luau` containing:
      """
      local process = require("@lute/process")
      print(table.concat(process.args, " "))
      print(string.sub(process.cwd(), -#"the shop") == "the shop")
      """
    When I run `neoc --allow @lute/process main.luau pears 3` in the folder `the shop`
    Then stdout is:
      """
      main.luau pears 3
      true
      """

  Scenario: What is for `neoc` is no argument of the script
    Given a file `main.luau` containing:
      """
      print(table.concat(require("@lute/process").args, " "))
      """
    When I run `neoc --allow @lute/process --no-native main.luau --no-native`
    Then stdout is "main.luau --no-native"

  Scenario: A script gets its arguments as `...` too
    Given a file `the shop/main.luau` containing:
      """
      print(...)
      """
    When I run `neoc main.luau pears 3` in the folder `the shop`
    Then stdout is "main.luau	pears	3"

  Scenario: A script ends the program with a status of its own
    Given a file `main.luau` containing:
      """
      print("closed")
      require("@lute/process").exit(3)
      print("open")
      """
    When I run `neoc --allow @lute/process main.luau`
    Then it exits with status 3
    And stdout is "closed"

  Scenario: A status of `false` does not end the program
    Given a file `main.luau` containing:
      """
      print(pcall(require("@lute/process").exit, false) == false)
      """
    When I run `neoc --allow @lute/process main.luau`
    Then stdout is "true"

  Scenario: One odd argument does not keep a script from the others
    Given a file `main.luau` containing:
      """
      local args = require("@lute/process").args
      print(#args .. " " .. args[3])
      """
    When I run `neoc --allow @lute/process main.luau` with an argument that is not UTF-8, and then `pears`
    Then stdout is "3 pears"

  # Only Unix lets a folder go while a program is in it. Elsewhere this only runs the script by its full path.
  Scenario Outline: A script runs in a folder that is gone
    Given a file `main.luau` containing:
      """
      print("open")
      """
    When I run `neoc` with the <kind> path of `main.luau` in a folder that was deleted
    Then stdout is "open"

    Examples:
      | kind     |
      | full     |
      | relative |

  Scenario: A project can have its own `@batteries`, because Lute's are only for its library
    Given a file `main.luau` containing:
      """
      print(require("@batteries/toml"))
      """
    And a file `.luaurc` containing:
      """
      { "aliases": { "batteries": "./mine" } }
      """
    And a file `mine/toml.luau` containing:
      """
      return "my own"
      """
    When I run `neoc main.luau`
    Then stdout is "my own"

  Scenario: A closed file says so, at the line of the script
    Given a file `main.luau` containing:
      """
      local fs = require("@lute/fs")
      local file = fs.open("prices", "w")
      fs.close(file)
      print(select(2, pcall(function() fs.read(file) end)))
      print(select(2, pcall(function() fs.write(file, "pears") end)))
      print(select(2, pcall(function() fs.close(file) end)))
      """
    When I run `neoc --allow @lute/fs main.luau`
    Then stdout is:
      """
      ./main.luau:4: File handle is closed
      ./main.luau:5: File handle is closed
      ./main.luau:6: File handle is already closed
      """

  Scenario: What is not built yet is not there
    Given a file `main.luau` containing:
      """
      print(pcall(require, "@lute/net") == false)
      """
    When I run `neoc main.luau`
    Then stdout is "true"

  Scenario: A script hears of changes in a folder until it stops watching
    Given a file `main.luau` containing:
      """
      local fs = require("@lute/fs")
      local handle
      fs.mkdir("shop")
      handle = fs.watch("shop", function(name, event)
        print(name, event.rename, event.change)
        handle:close()
      end)
      print("open")
      fs.mkdir("shop/fruit")
      """
    When I run `neoc --allow @lute/fs main.luau`
    Then stdout is:
      """
      open
      fruit	true	false
      """

  Scenario: All watchers hear of a change before the next one
    Given a file `main.luau` containing:
      """
      local fs = require("@lute/fs")
      local task = require("@lute/task")
      fs.mkdir("shop")
      local first = fs.watch("shop", function(name) print("first", name) end)
      local second = fs.watch("shop", function(name) print("second", name) end)
      fs.mkdir("shop/pears")
      fs.mkdir("shop/plums")
      task.wait(0.2)
      first:close()
      second:close()
      """
    When I run `neoc --allow @lute/fs main.luau`
    Then stdout is:
      """
      first	pears
      second	pears
      first	plums
      second	plums
      """

  Scenario: A script ends once nobody has the handle of what it watches
    Given a file `main.luau` containing:
      """
      local fs = require("@lute/fs")
      fs.watch(".", print)
      -- Until Luau collects.
      for _ = 1, 100 do buffer.create(1024 * 1024) end
      print("done")
      """
    When I run `neoc --allow @lute/fs main.luau`
    Then stdout is "done"

  Scenario: A watcher that nobody has the handle of lets go of the handles that its function has
    Given a file `main.luau` containing:
      """
      local fs = require("@lute/fs")
      local function forget()
        local other = fs.watch(".", print)
        fs.watch(".", function() print(other) end)
      end
      forget()
      -- Until Luau collects one after the other.
      for _ = 1, 300 do buffer.create(1024 * 1024) end
      print("done")
      """
    When I run `neoc --allow @lute/fs main.luau`
    Then stdout is "done"

  Scenario: A function that has its own handle hears of changes until it closes it
    Given a file `main.luau` containing:
      """
      local fs = require("@lute/fs")
      local function watch()
        local handle
        handle = fs.watch(".", function(name)
          print(name)
          handle:close()
        end)
      end
      watch()
      -- Until Luau collects.
      for _ = 1, 300 do buffer.create(1024 * 1024) end
      fs.mkdir("pears")
      """
    When I run `neoc --allow @lute/fs main.luau`
    Then stdout is "pears"

  Scenario: A closed watcher lets go of the handles that its function has
    Given a file `main.luau` containing:
      """
      local fs = require("@lute/fs")
      local other = fs.watch(".", print)
      local closed = fs.watch(".", function() print(other) end)
      other = nil
      closed:close()
      -- Until Luau collects.
      for _ = 1, 100 do buffer.create(1024 * 1024) end
      print("done")
      """
    When I run `neoc --allow @lute/fs main.luau`
    Then stdout is "done"

  Scenario: A script that only watches goes on
    Given a file `main.luau` containing:
      """
      local fs = require("@lute/fs")
      local task = require("@lute/task")
      local handle = fs.watch(".", print)
      print(typeof(handle), pcall(fs.watch, "plums", print))
      task.delay(0.2, function()
        handle:close()
        print("closed")
      end)
      """
    When I run `neoc --allow @lute/fs main.luau`
    Then stdout is:
      """
      WatchHandle	false	no such file or directory
      closed
      """
