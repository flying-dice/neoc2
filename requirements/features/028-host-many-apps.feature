@neocloud @postgresql
Feature: Host many apps on one server
  As an operator
  I want to host many apps on one server
  So that a broken one does not take down the rest

  Each app of `neocloud serve` has its own VMs, each on a thread of its own, its own connections to its database, and its own queue of waiting requests. So one that
  is busy, runs out of memory, ends or waits for PostgreSQL holds up only its own requests.

  Limits:
  - All apps share one process. A fault in native code would end the whole server, which is why apps cannot load native modules.
  - Processor time is shared by the system, which takes turns between the threads. It is not limited for each app.
  - Memory is limited for each app, and not for all together. A server needs 64 MiB for each app on each core for the VMs, if they use what they may. On top
    come the rows that queries have collected, up to 16 MiB for each of an app's 10 connections, what PostgreSQL [is sending on each](026-store-data-in-an-app.feature) at that moment, and what waits
    [outside of the VMs](024-open-an-app-at-a-url.feature).
  - PostgreSQL takes 100 connections for all apps, unless its settings say otherwise, and an app uses up to 10. So about 10 apps whose queries all wait could hold up those of others.
    With more connections, the next limit is that all queries of a server share 512 threads, with up to 10 for each app.
  - While an old version of an app still answers, it has its VMs, connections and threads beside those of the new one.

  Background:
    Given a file `shop/main.luau` containing:
      """
      local sqlx = require("@sqlx")
      local pool = sqlx.PgPool.connect("postgres://localhost/shop")
      require("@lute/net/server").serve(function()
        return sqlx.query("SELECT current_database()::text"):fetch_one(pool):get(0)
      end)
      """
    # It says when it is at a request. The long line gets that out of the buffer.
    And a file `blog/main.luau` containing:
      """
      local sqlx = require("@sqlx")
      local pool = sqlx.PgPool.connect("postgres://localhost/blog")
      local line = "at it\n" .. string.rep(".", 10000)
      local held = {}
      require("@lute/net/server").serve(function(request, server)
        print(line)
        if request.path == "/loop" then
          while true do end
        elseif request.path == "/query" then
          sqlx.query("SELECT pg_sleep(60)::text"):fetch_all(pool)
        elseif request.path == "/memory" then
          while true do table.insert(held, string.rep("x", 1000) .. #held) end
        elseif request.path == "/close" then
          -- With its server closed, the VM ends after this answer.
          server.close()
        end
        return ""
      end)
      """
    And a server with a database
    And I deploy the folder `shop` as `shop`
    And I deploy the folder `blog` as `blog`

  # Alone, because these look at how long an answer takes.
  @serial
  Scenario Outline: An app keeps answering beside one that is busy
    Given <clients> keep asking `/apps/blog/<path>`
    Then `GET /apps/shop/` answers "neocloud_app_shop" 100 times within 3 seconds each, while those clients wait for their first answer
    And all that those clients get is 504
    And NeoCloud reports nothing about `shop`

    Examples:
      | path  | clients                              |
      | loop  | as many clients as there are cores   |
      | query | 20 clients                           |

  @serial
  Scenario Outline: An app keeps answering beside one whose VMs end
    Given as many clients as there are cores keep asking `/apps/blog/<path>`
    Then `GET /apps/shop/` answers "neocloud_app_shop" 100 times within 3 seconds each, while those clients get at least 10 more answers
    And all that those clients get is <status>
    And stderr contains "blog: <report>"
    And NeoCloud reports nothing about `shop`

    Examples:
      | path   | status | report                                                                |
      | memory | 502    | ./main.luau:12: the script needs more memory than its limit of 64 MiB |
      | close  | 200    | it has closed its server, and starts again                            |
