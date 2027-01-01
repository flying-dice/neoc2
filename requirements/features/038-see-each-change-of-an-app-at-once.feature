@neocloud
Feature: See each change of an app at once
  As an app developer
  I want `neocloud dev` to run what I save
  So that I can try each change at the same URL without starting it again

  `neocloud dev` looks at the files of the app a few times a second. Once a change is complete, the changed app starts beside the one that runs, and then gets all new requests. The
  one before answers those that it has, and ends. This counts for all [files of an app](024-open-an-app-at-a-url.feature): its Luau files and `.luaurc`, and with a manifest also
  [`neocloud.json` and `public/`](034-give-an-app-only-what-it-names.feature). NeoCloud says on stdout when the app runs as it was last saved.

  If the changed app cannot be read or does not start, stderr says why, once, and the last version that worked goes on. The next change is tried again. Only the first start has to
  work, or else `neocloud dev` ends.

  The URL, the database, the KV values and the registry stay. Nothing of this reaches a server where the app is deployed, unless `dev` uses
  [its PostgreSQL](../NEOCLOUD.md#in-dev-and-deployed).

  Limits:
  - Variables of a script start anew with each change, and `main.luau` runs again. What it writes with SQL or KV as it starts stays, also if it then fails.
  - The name of the app stays. For another `app` in the manifest, start `neocloud dev` again.
  - Only other content is a change. But if the app's database cannot be opened, NeoCloud tries the same files again every few seconds, and reports the same failure only once.
    After any other failure, also of SQL that `main.luau` runs as it starts, change a file to try again.
  - A change while an app starts waits until that has started or failed. Only a repeated try, as above, is given up for it.
  - An open page in a browser does not load itself again.

  Background:
    Given a file `shop/neocloud.json` containing:
      """
      { "app": "shop", "apis": ["@neocloud/http", "@neocloud/kv", "@neocloud/env"], "vars": { "WHO": "Ada" } }
      """
    And a file `shop/public/index.html` containing:
      """
      <h1>Shop</h1>
      """
    And a file `shop/greeting.luau` containing:
      """
      return "Hello"
      """
    And a file `shop/main.luau` containing:
      """
      local env = require("@neocloud/env")
      local kv = require("@neocloud/kv")
      local greeting = require("./greeting")

      require("@neocloud/http").on_request(function(request)
        if request.path == "/count" then
          local count = (kv.get("count") or 0) + 1
          kv.put("count", count)
          return `count {count}`
        end
        return `{greeting} {env.get("WHO")}`
      end)
      """

  Scenario: Changes of a script, a helper, the manifest and a public file are there at the same URL
    When I run `neocloud dev shop`
    Then `GET /apps/shop/greet` answers 200 with "Hello Ada"
    And `GET /apps/shop/count` answers 200 with "count 1"
    When I save the file `shop/greeting.luau` containing:
      """
      return "Welcome"
      """
    Then soon `GET /apps/shop/greet` answers 200 with "Welcome Ada"
    And `GET /apps/shop/count` answers 200 with "count 2"
    When I save the file `shop/neocloud.json` containing:
      """
      { "app": "shop", "apis": ["@neocloud/http", "@neocloud/kv", "@neocloud/env"], "vars": { "WHO": "Grace" } }
      """
    Then soon `GET /apps/shop/greet` answers 200 with "Welcome Grace"
    When I save the file `shop/public/index.html` containing:
      """
      <h1>New shop</h1>
      """
    Then soon `GET /apps/shop/` answers with the file `shop/public/index.html`
    When I save the file `shop/main.luau` containing:
      """
      require("@neocloud/http").on_request(function() return "only this" end)
      """
    Then soon `GET /apps/shop/greet` answers 200 with "only this"
    And NeoCloud reports no error

  Scenario Outline: A change that fails says why, and the last version goes on
    When I run `neocloud dev shop`
    And I save the file `<file>` containing:
      """
      <content>
      """
    Then stderr contains "<error>"
    And stderr contains "shop: the last version that worked goes on"
    And `GET /apps/shop/greet` answers 200 with "Hello Ada"
    And `GET /apps/shop/` answers with the file `shop/public/index.html`

    Examples:
      | file               | content                                      | error                                      |
      | shop/main.luau     | local = 1                                    | main.luau:1:                               |
      | shop/main.luau     | print("on")                                  | shop: it ended without `on_request`        |
      | shop/greeting.luau | error("no pears")                            | greeting.luau:1: no pears                  |
      | shop/neocloud.json | { "apis": ["neocloud:cron"] }                | this NeoCloud does not offer `neocloud:cron` |
      | shop/neocloud.json | { "app": "blog", "apis": ["@neocloud/http"] } | shop: its name is now `blog`               |
      | shop/pears.so      | -                                            | shop: NeoCloud loads no native modules     |

  Scenario: The next change that works takes over from a broken one
    When I run `neocloud dev shop`
    And I save the file `shop/neocloud.json` containing:
      """
      {
      """
    Then stderr contains "shop: neocloud.json: EOF while parsing"
    And 2 seconds later stderr still has "EOF while parsing" only once
    And `GET /apps/shop/count` answers 200 with "count 1"
    When I save the file `shop/neocloud.json` containing:
      """
      { "app": "shop", "apis": ["@neocloud/http", "@neocloud/kv", "@neocloud/env"], "vars": { "WHO": "Grace" } }
      """
    Then soon `GET /apps/shop/greet` answers 200 with "Hello Grace"
    And `GET /apps/shop/count` answers 200 with "count 2"

  Scenario: A request that runs during a change is still answered
    Given a file `slow/main.luau` containing:
      """
      local task = require("@lute/task")
      require("@lute/net/server").serve(function()
        print(string.rep("begun ", 1000))
        task.wait(5)
        return "slow"
      end)
      """
    When I run `neocloud dev slow`
    Given a request to `/apps/slow/` is under way
    When I save the file `slow/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return "fast" end)
      """
    Then soon `GET /apps/slow/fast` answers 200 with "fast"
    And that request is answered 200 with "slow"
