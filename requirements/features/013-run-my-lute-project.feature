Feature: Run my Lute project
  As a Lute user
  I want to run my project's scripts with neoc, without changing them
  So that I can switch runtimes and keep my code

  The measure is Lute's own tests, at version 1.0.0. They run unchanged. A test file moves up from `@next` once it passes, and never back.

  What is not built yet is never a function that does nothing. A module of `@lute` that is not built cannot be loaded, which is an error. If only a part
  of one is not built, that is `nil`, so a script can check for it there. A module of Lute's own `@std` cannot be loaded either if it
  loads one of `@lute` that is not built. Otherwise it has all its functions, and they raise an error when they need what is missing.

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

    Examples: the rest of `@lute/process` and `@lute/system`, and `@lute/io`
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

    Examples: `@lute/luau`
      | file                         |
      | std/syntax/parser.test.luau  |
      | std/syntax/printer.test.luau |
      | std/syntax/query.test.luau   |
      | std/syntax/utils.test.luau   |
      | std/luau.test.luau           |

    Examples: `@lute/net`
      | file               |
      | lute/net.test.luau |
      | std/net.test.luau  |

    @next
    Examples: `@lute/vm`, and copying files
      | file              |
      | lute/vm.test.luau |
      | std/fs.test.luau  |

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
    When I run `neoc --allow=read,write main.luau`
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
      local ok, problem = pcall(require("@lute/fs").open, "no such file")
      print(ok, problem.code, string.find(problem.message, "Error opening file no such file", 1, true) == 1)
      """
    When I run `neoc --allow=read main.luau`
    Then stdout is "false	not_found	true"

  Scenario Outline: What reaches out of a script needs a permission
    Given a file `main.luau` containing:
      """
      <call>
      """
    When I run `neoc main.luau`
    Then it exits with status 1
    And stderr contains "--allow=<permission>"

    Examples:
      | call                                                    | permission  |
      | require("@lute/fs").open("prices")                      | read        |
      | require("@lute/fs").exists("prices")                    | read        |
      | require("@lute/fs").stat("prices")                      | read        |
      | require("@lute/fs").open("prices","w")                  | write       |
      | require("@lute/fs").remove("prices")                    | write       |
      | print(require("@lute/process").env.A)                   | environment |
      | require("@lute/process").env.A = "3"                    | environment |
      | require("@lute/process").run({"ls"})                    | programs    |
      | require("@lute/process").system("ls")                   | programs    |
      | require("@lute/fs").watch(".")                          | read        |
      | require("@lute/net/client").request("http://127.0.0.1") | network     |
      | require("@lute/net/server").serve(print)                | network     |

  Scenario: A script can ask about a file
    Given a file `main.luau` containing:
      """
      local fs = require("@lute/fs")
      fs.close(fs.open("prices", "w"))
      local prices = fs.stat("prices")
      print(prices.type, prices.size, prices.permissions.readonly)
      local year_2020 = 50 * 365 * 24 * 60 * 60 -- about, in seconds since 1970
      print(prices.modified:toSeconds() > year_2020)
      """
    When I run `neoc --allow=read,write main.luau`
    Then stdout is:
      """
      file	0	false
      true
      """

  Scenario: A script hears of changes in a folder
    Given a file `main.luau` containing:
      """
      local fs = require("@std/fs")
      local lute = require("@lute/fs")
      fs.createDirectory("shop")
      local watch
      watch = lute.watch("shop", function(name, event)
        print(name, event.change, event.rename)
        watch:close()
      end)
      fs.writeStringToFile("shop/pears", "3")
      """
    When I run `neoc --allow=read,write main.luau`
    Then it prints a line containing "pears	false	true"
    And it exits with status 0

  Scenario: A script answers requests over HTTP
    Given a file `main.luau` containing:
      """
      local net = require("@lute/net")
      local server = net.server.serve({
        port = 0,
        handler = function(request)
          if request.path == "/broken" then error("no pears", 0) end
          if request.path == "/text" then return "pears" end
          if request.path == "/nothing" then return nil end
          return {
            status = 201,
            headers = { ["X-Shop"] = "open" },
            body = `{request.method} {request.path} {request.query.fruit} {request.headers["x-pears"]} {request.body}`,
          }
        end,
      })
      local function ask(path, metadata)
        return net.client.request(`http://{server.hostname}:{server.port}{path}`, metadata)
      end
      local answer = ask("/buy?fruit=red%20pears&fruit=plums", { method = "POST", headers = { ["X-Pears"] = "3" }, body = "now" })
      print(answer.status, answer.ok, answer.headers["x-shop"], answer.body)
      for _, path in { "/text", "/broken", "/nothing" } do
        local answer = ask(path)
        print(answer.status, answer.ok, answer.body)
      end
      print(server.close(), server.close())
      """
    When I run `neoc --allow=network main.luau`
    Then stdout is:
      """
      201	true	open	POST /buy red pears 3 now
      200	true	pears
      500	false	Server error: no pears
      500	false	Handler must return a string or a response table
      true	false
      """

  Scenario: A client and a server talk over a WebSocket
    Given a file `main.luau` containing:
      """
      local net = require("@lute/net")
      local server
      server = net.server.serve({
        port = 0,
        websocket = {
          message = function(socket, message)
            print("server", typeof(message), socket:send(message))
          end,
          close = function(socket, code)
            print("server closed", code, socket:send("too late"))
            server.close()
          end,
        },
      })
      local socket
      socket = net.client.websocket(`ws://{server.hostname}:{server.port}`, {
        onopen = function()
          socket:send("pears")
          socket:send(buffer.fromstring("plums"))
        end,
        onmessage = function(message)
          print("client", typeof(message), if type(message) == "buffer" then buffer.tostring(message) else message)
          if type(message) == "buffer" then
            socket:close()
            print(pcall(socket.send, socket, "too late"))
          end
        end,
      })
      """
    When I run `neoc --allow=network main.luau`
    Then it exits with status 0
    And it prints a line containing "server	string	5"
    And it prints a line containing "server	buffer	5"
    And it prints a line containing "client	string	pears"
    And it prints a line containing "client	buffer	plums"
    And it prints a line containing "Invalid or closed websocket"
    And it prints a line containing "server closed	1005	0"

  Scenario: A server that cannot start says why
    Given a file `main.luau` containing:
      """
      local net = require("@lute/net")
      local function answer() return "pears" end
      local server = net.server.serve({ port = 0, handler = answer })
      print(pcall(net.server.serve, { port = server.port, handler = answer }))
      print(pcall(net.server.serve, { port = 0 }))
      print(pcall(net.server.serve, { port = 0, handler = answer, tls = { certfilename = "shop.pem" } }))
      print(pcall(net.client.request, "http://127.0.0.1:0/"))
      server.close()
      """
    When I run `neoc --allow=network main.luau`
    Then it exits with status 0
    And it prints a line containing "is it already in use? consider the reuseport option"
    And it prints a line containing "config table requires a handler function, websocket config, or both"
    And it prints a line containing "tls config requires 'keyfilename' (string)"
    And it prints a line containing "network request failed"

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
    When I run `neoc --allow=programs main.luau`
    Then stdout is:
      """
      pears
      and plums
      cherries
      closed
      """

  Scenario: A script that writes `nil` behind a text writes nothing
    Given a file `main.luau` containing:
      """
      require("@lute/io").write("pears", nil)
      """
    When I run `neoc main.luau`
    Then it fails with "main.luau:1: invalid argument #2 to 'write' (string expected, got nil)"
    And stdout is empty

  Scenario: A duration that is too large, or no number, is an error at the line of the script
    Given a file `main.luau` containing:
      """
      local duration = require("@lute/time").duration
      local hour = duration.hours(1)
      print(select(2, pcall(function() return hour / 0 end)))
      print(select(2, pcall(function() return hour / -0 end)))
      print(select(2, pcall(function() return hour * math.huge end)))
      print(select(2, pcall(function() return duration.weeks(1e300) end)))
      print(select(2, pcall(function() return duration.create(0, 0) / 0 end)))
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      main.luau:3: duration is too large
      main.luau:4: duration is too large
      main.luau:5: duration is too large
      main.luau:6: duration is too large
      main.luau:7: duration is too large
      """

  Scenario: A duration has the digits that it has in Lute, and loses no nanosecond after that
    Given a file `main.luau` containing:
      """
      local duration = require("@lute/time").duration
      print(tostring(duration.seconds(1.2)), tostring(duration.milliseconds(1200)))
      print(tostring(duration.create(10000000, 1) * 1), tostring(duration.seconds(2 ^ 40)))
      print(tostring(duration.create(4, 2) / 3))
      print(tostring(duration.seconds(3) / 2.5), tostring(duration.milliseconds(800) * 1.5))
      print(duration.create(18143999, 999999999):toDays())
      print(tostring(duration.nanoseconds(2 ^ 33 * 1e9 + 999999488))) -- `//` gives a second too many
      print(tostring(duration.milliseconds(2 ^ 62 + 25600))) -- the same
      print(tostring(duration.seconds(2 ^ 47 + 2 ^ 45) * (0.5 + 2 ^ -53))) -- more than 128 bits on the way
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      1.199999999	1.200000000
      10000000.000000001	1099511627776.000000000
      1.333333334
      1.200000000	1.200000000
      209
      8589934592.999999488
      4611686018427413.504000000
      87960930222080.019531250
      """

  Scenario: The programs that a script starts see the environment that it has set
    Given a file `main.luau` containing:
      """
      local process = require("@lute/process")
      process.env.PEARS = "3"
      process.env.PLUMS = "4"
      process.env.CHERRIES = nil
      print(process.env.PEARS, process.env.CHERRIES)
      print(process.run({ process.execPath(), "--allow=environment", "child.luau" }, { env = { PLUMS = "5" } }).stdout)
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
    When I run `neoc --allow=environment,programs main.luau`
    Then stdout is:
      """
      3	nil
      3	3	5

      nil
      """

  Scenario: A program that does not start is an error with a code
    Given a file `main.luau` containing:
      """
      local ok, problem = pcall(require("@lute/process").run, { "./no such program" })
      print(ok, problem.code)
      """
    When I run `neoc --allow=programs main.luau`
    Then stdout is "false	not_found"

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

  Scenario: A script knows the computer that it runs on
    Given a file `main.luau` containing:
      """
      local system = require("@lute/system")
      print(system.hostName() ~= "", system.uptime() > 0)
      print(system.totalMemory() > 0, system.freeMemory() >= 0 and system.freeMemory() <= system.totalMemory())
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      true	true
      true	true
      """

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
    When I run `neoc main.luau`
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
    When I run `neoc main.luau`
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
    When I run `neoc main.luau`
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
    When I run `neoc --allow=read main.luau`
    Then stdout is:
      """
      price	number
      nil
      """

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
    When I run `neoc --allow=read main.luau`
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
    When I run `neoc --allow=read main.luau`
    Then stdout is "number	number"

  Scenario: Syntax that Lute has no tree for is an error, and not a tree without it
    Given a file `main.luau` containing:
      """
      print(pcall(require("@std/syntax/parser").parse, "local pears = 3\nconst plums = 4"))
      """
    When I run `neoc main.luau`
    Then it prints a line containing "Lute has no shape for the syntax at 2:1"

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
    When I run `neoc main.luau pears 3` in the folder `the shop`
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
    When I run `neoc --no-native main.luau --no-native`
    Then stdout is "main.luau --no-native"

  @next
  Scenario: A script gets its arguments as `...` too
    Given a file `the shop/main.luau` containing:
      """
      print(...)
      """
    When I run `neoc main.luau pears 3` in the folder `the shop`
    Then it prints a line containing "pears"

  Scenario: A script ends the program with a status of its own
    Given a file `main.luau` containing:
      """
      print("closed")
      require("@lute/process").exit(3)
      print("open")
      """
    When I run `neoc main.luau`
    Then it exits with status 3
    And stdout is "closed"

  Scenario: A status of `false` does not end the program
    Given a file `main.luau` containing:
      """
      print(pcall(require("@lute/process").exit, false) == false)
      """
    When I run `neoc main.luau`
    Then stdout is "true"

  Scenario: One odd argument does not keep a script from the others
    Given a file `main.luau` containing:
      """
      local args = require("@lute/process").args
      print(#args .. " " .. args[3])
      """
    When I run `neoc main.luau` with an argument that is not UTF-8, and then `pears`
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

  Scenario: What is not built yet is not there
    Given a file `main.luau` containing:
      """
      print(require("@lute/fs").copy)
      print(pcall(require, "@lute/vm") == false)
      print(type(require("@std/fs").copy))
      print(pcall(require("@std/fs").copy, "main.luau", "copy.luau") == false)
      """
    When I run `neoc main.luau`
    Then stdout is:
      """
      nil
      true
      function
      true
      """
