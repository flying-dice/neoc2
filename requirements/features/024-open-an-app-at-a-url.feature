@neocloud
Feature: Open an app at a URL
  As an app developer
  I want NeoCloud to answer requests with my app
  So that others can open it at a URL

  An app is a folder with a `main.luau` that calls `serve` of Lute's `@lute/net/server`. With [the packages of
  Lute's library](http://pages.beluga-sirius.net/neoc2-docs-9678d1/command-line.html#use-lute-modules) it also runs with `neoc`, which takes the address from that call. On
  NeoCloud the server has the address: the app is at `/apps/NAME/`, where `NAME` is the one of its folder, and it gets the path behind that. Whatever the app gives as
  `hostname`, `port`, `reuseport` and `tls` changes nothing. An app can serve once at a time in each VM.

  The host owns the cores, as in OpenResty. The app runs in one VM for each core, each on a thread of its own, and each request is a task in one of them. A request goes to
  whichever VM is free first. So `main.luau` runs once for each core, and a variable is only shared by the requests of one VM: an app cannot keep a login in one.

  An app gets Luau's own libraries, its own files with `require`, and these modules of Lute: `@lute/task`, `@lute/time`, `@lute/crypto` and `@lute/net/server`, and
  [`@sqlx` for its own database](026-store-data-in-an-app.feature). What `@std` does with these is there if NeoCloud was [built with it](../../crates/neocloud/BUNDLE.md).
  It gets no other module: nothing for files, programs, other servers or Rust's std, and no native module. The password functions of `@lute/crypto`
  are refused too, because each call takes 1 GiB.

  The aliases `@lute`, `@std`, `@sqlx`, `@neoc` and `@rust` belong to NeoCloud, in upper or lower case. An app cannot give them another meaning in its `.luaurc`. That is so
  for `@std` also if NeoCloud was built without it: then `@std/fs` still says which module is refused, and `@std/json` is not found, whatever the app has by that name. So an
  app that brings its own copy of `@std` needs another alias for it, such as `@mystd`. All others are the app's, but for Luau's `@self`.

  Each VM of an app may hold 64 MiB. One that needs more is stopped with all of its requests, and NeoCloud starts a new one. A VM whose app ends starts again too, at most
  once a second. A request has 10 seconds to get its answer, and the time that it waits for a VM counts. Then the client gets a 504, and the request is stopped, also
  while it waits. One that no VM has started by then never starts. The others of its VM go on. Its URL may have 4 KiB, its head has 10 seconds to come, and its body
  30 seconds and 8 MiB. The head of an answer may have 1,000 headers and 64 KiB. A client that takes nothing of an answer for 10 seconds is cut off. An app may have
  2,000 files and 8 MiB of them. Only Luau files and `.luaurc` count.
  Other hidden files and folders are left out, and an app with a link is refused.

  The bodies of an app that wait for a VM may take 64 MiB of the server, and so may its answers that wait for their clients. What has no room then is refused with 503, so
  one app does not use up the room of another. This room belongs to the app by its name: a new version gets no more while the one before still answers. To size a server,
  count this room and the memory of the VMs for each app, and also the VMs of an old version until it has answered its last request.
  [Uploads to the API](027-deploy-an-app.feature) have 64 MiB of their own.

  Limits:
  - A request that calculates without a pause holds up all others of its VM until its 10 seconds are over. Their time goes on meanwhile.
  - What a stopped request holds is released before the next turn of its VM, so after the turn of a request that is busy at that moment. What the app has put in its own variables and
    tables stays, as after any other request.
  - No request becomes a WebSocket: `server:upgrade` returns false.
  - An answer cannot have the same header twice, as in Lute.
  - Apps are not kept apart in the browser: all of them have the same origin.
  - All apps run in one process. The limits keep their VMs apart, but a fault in native code would end all of them. So apps can load no native modules.

  Background:
    Given a file `hello/main.luau` containing:
      """
      local net = require("@lute/net")
      local task = require("@lute/task")
      local pages = require("./pages")

      net.server.serve({
        port = 4000,
        handler = function(request)
          if request.path == "/slow" then
            task.wait(0.5)
          end
          return pages[request.path] and pages[request.path](request) or { status = 404, body = "no such page" }
        end,
      })
      """
    And a file `hello/pages.luau` containing:
      """
      local held = {}
      return {
        ["/"] = function() return "<h1>Hello</h1>" end,
        ["/slow"] = function() return "slow" end,
        ["/a%20b"] = function(request) return request.query.fruit end,
        ["/sent"] = function(request)
          return { status = 201, headers = { ["X-Kind"] = request.headers["x-kind"] }, body = `{request.method} {request.body}` }
        end,
        ["/busy"] = function()
          require("@lute/task").wait(0.01)
          local start = os.clock()
          while os.clock() - start < 2 do end
          return "busy"
        end,
        ["/fails"] = function() error("no pears") end,
        ["/large"] = function() while true do table.insert(held, string.rep("x", 1000) .. #held) end end,
        ["/split"] = function() return { headers = { Fruit = "pears\r\nOther: 1" } } end,
        ["/heads"] = function()
          local headers, value = {}, string.rep("x", 1000000)
          for number = 1, 900 do headers[`Fruit-{number}`] = value end
          return { headers = headers }
        end,
        ["/endless"] = function() while true do end end,
        ["/long"] = function()
          local start = os.clock()
          while os.clock() - start < 8 do end
          return "long"
        end,
      }
      """

  Scenario: An app answers at its URL
    When I run `neocloud dev hello`
    Then NeoCloud says that `hello` is at `/apps/hello/`
    And `GET /apps/hello/` answers 200 with "<h1>Hello</h1>"
    And `GET /apps/hello/other` answers 404 with "no such page"
    And `GET /apps/other/` answers 404 with "there is no app `other`"
    And `GET /apps/hello` leads to `/apps/hello/`

  Scenario: An app gets the whole request, as with neoc
    When I run `neocloud dev hello`
    Then `GET /apps/hello/a%20b?fruit=red+pears` answers 200 with "red pears"
    And `put /apps/hello/sent` with the header `X-Kind: fruit` and the body "pears" answers 201 with "PUT pears"
    And that answer has the header `x-kind: fruit`

  Scenario: Requests that wait do not hold up each other
    When I run `neocloud dev hello`
    Then 200 requests at once to `/apps/hello/slow` are all answered within 5 seconds

  Scenario: A request that calculates holds up only its own VM
    When I run `neocloud dev hello`
    Then 100 requests to `/apps/hello/` are answered while one to `/apps/hello/busy` calculates

  Scenario: A request that never ends does not take its VM away
    When I run `neocloud dev hello`
    Then as many requests as there are cores to `/apps/hello/endless` answer 504
    And as many requests as there are cores to `/apps/hello/` answer 200

  Scenario: A request that has waited for a VM has only the rest of its time
    When I run `neocloud dev hello`
    And as many requests as there are cores to `/apps/hello/long` are calculating
    Then as many requests as there are cores to `/apps/hello/endless` answer 504
    And as many requests as there are cores to `/apps/hello/` answer 200 within 4 seconds

  Scenario: An app uses all cores
    Given a file `cores/main.luau` containing:
      """
      local vm = tostring({})
      require("@lute/net/server").serve(function()
        local start = os.clock()
        while os.clock() - start < 0.05 do end
        return vm
      end)
      """
    When I run `neocloud dev cores`
    Then many requests at once to `/apps/cores/` get as many different answers as there are cores

  Scenario: An error in a request is only one of that request
    When I run `neocloud dev hello`
    Then `GET /apps/hello/fails` answers 500 with "Server error: ./pages.luau:15: no pears"
    And `GET /apps/hello/split` answers 500 with "the app gave an answer that is not HTTP"
    And `GET /apps/hello/heads` answers 500 with "the head of the app's answer is too large"
    And `GET /apps/hello/` answers 200 with "<h1>Hello</h1>"

  Scenario: An app that needs too much memory starts again
    When I run `neocloud dev hello`
    Then `GET /apps/hello/large` answers 502 with "the app stopped before it answered"
    And stderr contains "hello: ./pages.luau:16: the script needs more memory than its limit of 64 MiB"
    And as many requests as there are cores to `/apps/hello/` answer 200

  Scenario: A request that is too large is refused
    When I run `neocloud dev hello`
    Then `POST /apps/hello/sent` with a body of 9 MiB answers 413
    And `GET /apps/hello/` with a query that makes its URL 4096 bytes long answers 200
    And `GET /apps/hello/` with a query that makes its URL 4097 bytes long answers 414

  Scenario Outline: An app only gets modules that reach nothing else
    Given a file `reach/main.luau` containing:
      """
      <script>
      require("@lute/net/server").serve(function() return "" end)
      """
    When I run `neocloud dev reach`
    Then it fails with "<error>"

    Examples:
      | script                                                     | error                                                      |
      | require("@lute/fs")                                        | NeoCloud does not offer `@lute/fs` to apps                 |
      | require("@lute/process")                                   | NeoCloud does not offer `@lute/process` to apps            |
      | require("@std/fs")                                         | NeoCloud does not offer `@lute/fs` to apps                 |
      | require("@internal/arguments")                             | @internal is not a valid alias                             |
      | require("@neoc/program")                                   | could not resolve child component "program"                |
      | require("@neoc/fs")                                        | could not resolve child component "fs"                     |
      | require("@neoc/handles")                                   | could not resolve child component "handles"                |
      | require("@lute/net").client.request("http://127.0.0.1:1")  | NeoCloud does not let apps reach other servers             |
      | require("@lute/crypto").password.hash("pears")             | NeoCloud does not offer the password functions             |
      | require("../hello/pages")                                  | ../hello/pages                                             |
      | require("@lute/vm").create("./main")                       | a script with limits cannot create a VM                    |

  Scenario: The aliases of an app do not replace `@lute`, `@std` or `@sqlx`
    Given a file `alias/.luaurc` containing:
      """
      { "aliases": { "lute": "./mine", "std": "./mine", "sqlx": "./mine", "mystd": "./mine" } }
      """
    And a file `alias/mine/init.luau` containing:
      """
      return {}
      """
    And a file `alias/mine/time.luau` containing:
      """
      return {}
      """
    And a file `alias/mine/pears.luau` containing:
      """
      return "mine"
      """
    And a file `alias/main.luau` containing:
      """
      assert(require("@lute/time").duration)
      assert(require("@sqlx").PgPool)
      assert(not pcall(require, "@std/pears"))
      assert(require("@mystd/pears") == "mine")
      require("@lute/net/server").serve(function() return "not mine" end)
      """
    When I run `neocloud dev alias`
    Then `GET /apps/alias/` answers 200 with "not mine"

  Scenario Outline: An app has no links to files elsewhere
    Given a link `linked/<link>` to `<target>`
    When I run `neocloud dev linked`
    Then it fails with "linked: `<link>` is a link or no ordinary file"

    Examples:
      | link      | target          |
      | main.luau | hello/main.luau |
      | shared    | hello           |

  Scenario Outline: What is no app does not start
    Given a file `<folder>/<file>` containing:
      """
      <script>
      """
    When I run `neocloud dev <folder>`
    Then it fails with "<error>"

    Examples:
      | folder | file        | script       | error                                                                                      |
      | empty  | other.luau  | print("on")  | empty: there is no `main.luau`                                                             |
      | quiet  | main.luau   | print("on")  | quiet: it ended without `serve` of `@lute/net/server`                                      |
      | broken | main.luau   | error("no")  | broken: ./main.luau:1: no                                                                  |
      | Shop   | main.luau   | print("on")  | `Shop` is no name for an app: it takes up to 48 of `a` to `z`, `0` to `9` and `-` between them |
      | native | pears.so    | -            | native: NeoCloud loads no native modules, such as `pears.so`                               |
