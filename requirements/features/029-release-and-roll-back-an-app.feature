@neocloud @postgresql
Feature: Release and roll back an app
  As an app developer
  I want to release a new version while people use my app
  So that I can do it at any time

  As an operator
  I want to go back to an earlier version
  So that I can undo a bad release without rebuilding it

  Each [deployment](027-deploy-an-app.feature) that runs is a version of its app, with a number: 1, 2, 3. One that is refused gets none. The server keeps the files of the 20
  versions that were live last. The one that is live counts, so the one before it is always there, however old it is. The next deployment deletes the others.

  | Request                            | What it does                                                                                          |
  | ---------------------------------- | ----------------------------------------------------------------------------------------------------- |
  | `GET /api/apps/NAME/deployments`   | Lists the versions that are kept, the newest first, and which one is live.                            |
  | `POST /api/apps/NAME/rollback`     | Makes the version in the body live again, such as `{"version": 3}`. Answers 200 once it runs.         |

  So an operator lists the versions and goes back with
  `curl --fail-with-body --json '{"version": 3}' -H "Authorization: Bearer $TOKEN" URL/api/apps/NAME/rollback`. The version keeps its number, and the next deployment gets
  one that no version of the app had. Going back to the version that is live starts it anew. In the list, `deployed_at` is when a version came, and `live_at` when it last
  became the live one.

  A release and a rollback go the same way. The version starts beside the one that is live, is kept as the live one, and then gets all new requests. The one before
  answers those that it has, and ends. If the version does not start, or PostgreSQL fails, the one before goes on, and is also the one that runs after a restart.

  Limits:
  - The data of an app stays as it is, also in a rollback. Both versions use it at the same time for a while, and `main.luau` of the earlier one runs again. So change tables in
    steps: add what is new in one release, and remove what is old only in a later one. Then the version before still works. One from longer ago may start, and fail later.
    What a version writes stays, also what its `main.luau` writes as it starts, and also if it then fails to start. Only a backup brings data back.
  - Nothing holds a rollback: the next deployment is live again, also one from CI.
  - Changes come one after the other, for all apps of the server. The one that arrives last counts. An operator who goes back or lists the versions while a deployment runs waits for its end.
  - No earlier version stays in memory, so a rollback takes as long as the app needs to start.
  - A server from before there were versions cannot use the database any more once this one has started with it: it stops with `cannot use the database`. The change is made as
    a whole or not at all. The only way back to such a server is a backup of the database from before, so make one first.
  - Should the database have apps of such a server beside the versions all the same, this one does not start, changes nothing, and says what to do. It does not choose between them.
  - An app that is removed loses all its versions. If it is deployed again, that is version 1.

  Background:
    Given a file `old/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return "old" end)
      """
    And a file `new/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return "new" end)
      """
    And a server with a database
    And I deploy the folder `old` as `shop`

  Scenario: An operator undoes a release, also for after a restart
    When I deploy the folder `new` as `shop`
    Then the API answers 201 with `{"name":"shop","path":"/apps/shop/","state":"running","version":2}`
    When I go back to version 1 of `shop`
    Then the API answers 200 with `{"name":"shop","path":"/apps/shop/","state":"running","version":1}`
    And `GET /apps/shop/` answers 200 with "old"
    When the server starts again
    Then `GET /apps/shop/` answers 200 with "old"
    And the versions of `shop` are `2, 1 (live)`

  Scenario: A version that was undone can come back, and its number is not used again
    Given I deploy the folder `new` as `shop`
    And I go back to version 1 of `shop`
    When I go back to version 2 of `shop`
    Then `GET /apps/shop/` answers 200 with "new"
    When I go back to version 1 of `shop`
    And I deploy the folder `new` as `shop`
    Then the versions of `shop` are `3 (live), 2, 1`

  Scenario: Going back twice to the same version stays there
    Given I deploy the folder `new` as `shop`
    And I go back to version 1 of `shop`
    When I go back to version 1 of `shop`
    Then the API answers 200 with `{"name":"shop","path":"/apps/shop/","state":"running","version":1}`
    And `GET /apps/shop/` answers 200 with "old"
    And the versions of `shop` are `2, 1 (live)`

  Scenario: The version that was live before is kept, however old it is
    Given I deploy the folder `new` as `shop` 19 times
    And I go back to version 1 of `shop`
    When I deploy the folder `new` as `shop`
    Then the versions of `shop` are `21 (live), 20, 19, 18, 17, 16, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 1`
    When I go back to version 2 of `shop`
    Then the API answers 404 with `{"error":"there is no version 2 of `shop`"}`
    And `GET /apps/shop/` answers 200 with "new"
    When I go back to version 1 of `shop`
    Then `GET /apps/shop/` answers 200 with "old"

  # Alone, because it uses all cores.
  @serial
  Scenario: Clients notice neither a release nor a rollback
    Given clients ask for `/apps/shop/` all the time
    When I deploy the folder `new` as `shop`
    Then `GET /apps/shop/` answers 200 with "new"
    When I go back to version 1 of `shop`
    Then `GET /apps/shop/` answers 200 with "old"
    And each answer to those clients was 200 with "old" or "new"

  @serial
  Scenario: A request that runs is still answered when its version is undone
    Given a file `slow/main.luau` containing:
      """
      local task = require("@lute/task")
      require("@lute/net/server").serve(function()
        print(string.rep("begun ", 1000))
        task.wait(2)
        return "slow"
      end)
      """
    And I deploy the folder `slow` as `shop`
    And a request to `/apps/shop/` is under way
    When I go back to version 1 of `shop`
    Then `GET /apps/shop/` answers 200 with "old"
    And that request is answered 200 with "slow"

  Scenario: A release that does not start is no version
    Given a file `broken/main.luau` containing:
      """
      error("no")
      """
    When I deploy the folder `broken` as `shop`
    Then the API answers 422 with `{"error":"shop: ./main.luau:1: no"}`
    And `GET /apps/shop/` answers 200 with "old"
    And the versions of `shop` are `1 (live)`
    When the server starts again
    Then `GET /apps/shop/` answers 200 with "old"

  Scenario: The data stays, and a version that no longer suits it does not take over
    Given a file `first/main.luau` containing:
      """
      local sqlx = require("@sqlx")
      local pool = sqlx.PgPool.connect("postgres://localhost/notes")
      sqlx.raw_sql("CREATE TABLE IF NOT EXISTS notes (note text)"):execute(pool)
      sqlx.query("SELECT note FROM notes"):fetch_all(pool)
      require("@lute/net/server").serve(function(request)
        if request.method == "POST" then
          sqlx.query("INSERT INTO notes (note) VALUES ($1)"):bind(request.body):execute(pool)
        end
        return "first " .. sqlx.query("SELECT coalesce(string_agg(note, ' '), 'none') FROM notes"):fetch_one(pool):get(0)
      end)
      """
    And a file `second/main.luau` containing:
      """
      local sqlx = require("@sqlx")
      local pool = sqlx.PgPool.connect("postgres://localhost/notes")
      sqlx.raw_sql("ALTER TABLE notes ADD COLUMN IF NOT EXISTS author text"):execute(pool)
      require("@lute/net/server").serve(function(request)
        if request.method == "POST" then
          sqlx.query("INSERT INTO notes VALUES ($1, 'Ada')"):bind(request.body):execute(pool)
        elseif request.path == "/rename" then
          sqlx.raw_sql("ALTER TABLE notes RENAME COLUMN note TO content"):execute(pool)
          return "renamed"
        end
        return "second " .. sqlx.query("SELECT coalesce(string_agg(author, ' '), 'none') FROM notes"):fetch_one(pool):get(0)
      end)
      """
    And I deploy the folder `first` as `notes`
    And I deploy the folder `second` as `notes`
    Then `POST /apps/notes/` with the header `X-Kind: note` and the body "pears" answers 200 with "second Ada"
    When I go back to version 1 of `notes`
    Then `GET /apps/notes/` answers 200 with "first pears"
    When I go back to version 2 of `notes`
    Then `GET /apps/notes/rename` answers 200 with "renamed"
    When I go back to version 1 of `notes`
    Then the API answers 422
    And `GET /apps/notes/` answers 200 with "second Ada"
    And the versions of `notes` are `2 (live), 1`
    When the server starts again
    Then `GET /apps/notes/` answers 200 with "second Ada"
    And the versions of `notes` are `2 (live), 1`

  Scenario: A rollback that PostgreSQL does not keep changes nothing
    Given I deploy the folder `new` as `shop`
    And something else has locked the database
    When I go back to version 1 of `shop`
    Then the API answers 500 with `{"error":"the database of the server fails: nothing has changed"}`
    And `GET /apps/shop/` answers 200 with "new"
    And the versions of `shop` are `2 (live), 1`

  Scenario: Changes at the same time come one after the other
    When 4 operators deploy the folder `new` as `shop`, and 2 go back to version 1, all at the same time
    Then each of them is answered as if it were alone, and `shop` has the versions 5 to 1
    And `GET /apps/shop/` answers with "old" if version 1 is live, and else with "new"
    When the server starts again
    Then the same version of `shop` is live
    And `GET /apps/shop/` answers with "old" if version 1 is live, and else with "new"

  Scenario: An app that no longer starts can be undone
    Given I deploy the folder `new` as `shop`
    And version 2 of `shop` in the database has the script `error("no")`
    When the server starts again
    Then `GET /apps/shop/` answers 502 with "the app does not run"
    When I go back to version 1 of `shop`
    Then `GET /apps/shop/` answers 200 with "old"

  Scenario: Apps that were deployed before there were versions are version 1
    Given the database is one from before there were versions, with `shop` in it
    When the server starts again
    Then `GET /apps/shop/` answers 200 with "old"
    And the versions of `shop` are `1 (live)`
    When I deploy the folder `new` as `shop`
    And the server starts again
    Then `GET /apps/shop/` answers 200 with "new"
    And the versions of `shop` are `2 (live), 1`
    And a server from before there were versions finds no database that it can use

  Scenario: Apps of an older server beside the versions are the operator's to sort out
    Given an older server has made its table, with `blog` in it
    When I try to start the server again
    Then it fails with "an older server has kept apps in neocloud.app_files, beside the versions of this one. Nothing has changed."
    And the older server's table still has `blog`
    When I run `ALTER TABLE neocloud.app_files RENAME TO older_app_files` in the database
    And the server starts again
    Then `GET /apps/shop/` answers 200 with "old"
    And the versions of `shop` are `1 (live)`

  Scenario: An empty table of an older server is no reason not to start
    Given an older server has made its table, with no app in it
    When the server starts again
    Then the versions of `shop` are `1 (live)`
    And a server from before there were versions finds no database that it can use

  Scenario Outline: What cannot be gone back to is refused
    When I send `<request>` with the token and the body `<body>`
    Then the API answers <status> with `{"error":"<error>"}`

    Examples:
      | request                      | body            | status | error                                                    |
      | POST /api/apps/shop/rollback | {"version": 7}  | 404    | there is no version 7 of `shop`                          |
      | POST /api/apps/blog/rollback | {"version": 1}  | 404    | there is no app `blog`                                   |
      | POST /api/apps/shop/rollback | {}              | 400    | the body has to name a version, such as `{\\"version\\":3}`   |
      | POST /api/apps/shop/rollback | {"version": -1} | 400    | the body has to name a version, such as `{\\"version\\":3}`   |
      | GET /api/apps/blog/deployments |               | 404    | there is no app `blog`                                   |

  Scenario Outline: Nobody gets to the versions without the token
    When I send `<request>` with the header `X-Kind: none`
    Then the API answers 401 with `{"error":"this needs the token of the server"}`

    Examples:
      | request                        |
      | GET /api/apps/shop/deployments |
      | POST /api/apps/shop/rollback   |
