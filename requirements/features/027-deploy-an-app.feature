@neocloud @postgresql
Feature: Deploy an app
  As an app developer
  I want to send my app to a running server
  So that it is at its URL from then on

  `neocloud serve` answers requests with all deployed apps, each [at its URL](024-open-an-app-at-a-url.feature), and has an API to manage them. It takes its settings from
  the environment, where no other user of the computer sees them. `NEOCLOUD_DATABASE_URL` is the PostgreSQL database that keeps the apps, and each app gets [one of its
  own](026-store-data-in-an-app.feature) beside it. `NEOCLOUD_API_TOKEN` is what every request to the API has to bring, as `Authorization: Bearer TOKEN`. Without one of
  them it does not start.

  | Request                            | What it does                                                                                    |
  | ---------------------------------- | ----------------------------------------------------------------------------------------------- |
  | `POST /api/apps/NAME/deployments`  | Deploys the app in the body, a `.tar.gz` with `main.luau` at its top. Answers 201 once it runs. |
  | `POST /api/apps/NAME/create`       | Does the same, but only for a new app. Answers 409 if the name is taken.                        |
  | `POST /api/apps/NAME/replace`      | Does the same, but only for the app that was seen. Answers 409 if it is another one by now.     |
  | `GET /api/apps`                    | Lists the apps: path, live version, and whether each is `starting`, `running` or has `failed`.  |
  | `DELETE /api/apps/NAME`            | Removes an app and all its versions, but not its data. Answers 204.                             |

  So a folder is deployed with `tar -czf APP.tar.gz -C FOLDER . && curl --fail-with-body --data-binary @APP.tar.gz -H "Authorization: Bearer $TOKEN" URL/api/apps/NAME/deployments`.
  Not through a pipe: if `tar` cannot read a file, that would deploy the app without it.

  Answers are JSON. A refusal is `{"error": "..."}`, with 400 for a name that no app can have, 401 without the token, 404 for an app that is not there, 422 for an app that cannot
  run, and 500 if PostgreSQL fails. Then the server goes on with the apps and files that it had. Only if PostgreSQL does not confirm a change, the answer says to send it again. A deployment under the name of
  another app takes its place, once the new one runs, as [its next version](029-release-and-roll-back-an-app.feature). Who wants a new app uses `create` instead. The server looks
  whether the name is free when the change has its turn, so of two that create the same name at once, only one succeeds. An app that only has [a source](043-follow-the-releases-of-an-app.feature) has its name too.

  Who wants to replace an app only as they have seen it uses `replace`. With the header `X-NeoCloud-Revisions: 1`, the list of apps has a `revision` for each. An app gets a new one whenever it is
  deployed, rolled back or started, and none comes again. `replace` takes it in the header `X-NeoCloud-Revision`, and answers 400 without one.

  When the server starts, its apps start one after the other, each loaded from the database when it has its turn. One that cannot be loaded or does not start has `failed`, and
  the others start. A request for one that has not started yet waits for up to 10 seconds, and then gets 503. Only if the server cannot read which apps there are, it does not
  start.

  Limits:
  - An archive may have 8 MiB, and 64 MiB unpacked. What counts of it is the same as in a folder.
  - An app that is removed or replaced gets no more requests. Those that it has are still answered, and then everything of it ends, also tasks in the background. So work
    that it has left to do after an answer is cut off. The same goes for an app that is refused. Only what runs at that moment in PostgreSQL, in Rust or in one of Luau's
    own functions, such as `string.find`, still runs to its end. A statement can take 10 seconds, and what it changes stays.
  - What `main.luau` does to the app's database as it starts stays, also if the deployment is refused then. The app before it goes on with that database, so such changes have to suit both.
  - Uploads that are not deployed yet may take 64 MiB of the server, apart from [what the apps may take](024-open-an-app-at-a-url.feature). So no app holds up a deployment.
  - Each app can have 10 connections to PostgreSQL, whatever that has room for in all.
  - One server at a time uses a database. A second one would not hear of changes.
  - The server has no HTTPS of its own, and connects to PostgreSQL without encryption. For others than its own computer it needs something in front.

  Background:
    Given a file `hello/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return require("./page") end)
      """
    And a file `hello/page.luau` containing:
      """
      return "Hello"
      """
    And a server with a database

  Scenario: An app is at its URL after it is deployed
    When I deploy the folder `hello` as `shop`
    Then the API answers 201 with `{"name":"shop","path":"/apps/shop/","state":"running","version":1}`
    And `GET /apps/shop/` answers 200 with "Hello"
    And `GET /apps/shop` leads to `/apps/shop/`

  Scenario: Deployed apps survive a restart
    Given I deploy the folder `hello` as `shop`
    And I deploy the folder `hello` as `blog`
    When the server starts again
    Then `GET /apps/shop/` answers 200 with "Hello"
    And `GET /apps/blog/` answers 200 with "Hello"

  Scenario: A deployment takes the place of the one before
    Given I deploy the folder `hello` as `shop`
    And a file `other/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return "other" end)
      """
    When I deploy the folder `other` as `shop`
    Then `GET /apps/shop/` answers 200 with "other"
    When the server starts again
    Then `GET /apps/shop/` answers 200 with "other"

  Scenario: A new app does not take the place of another one
    Given I deploy the folder `hello` as `shop`
    When I send `POST /api/apps/shop/create`
    Then the API answers 409 with `{"error":"the name `shop` is taken: nothing has changed"}`
    And `GET /apps/shop/` answers 200 with "Hello"
    When I send `GET /api/apps/shop`
    Then the API answers 200 with `{"name":"shop","path":"/apps/shop/","problem":null,"state":"running","version":1}`
    When I send `DELETE /api/apps/shop`
    And I send `POST /api/apps/shop/create`
    # The name is free again, so the server looks at the body, which is empty.
    Then the API answers 422 with `{"error":"shop: this is no `.tar.gz`, or a part of it is missing"}`

  Scenario: A replacement takes the place only of the app that was seen
    Given a file `other/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return "other" end)
      """
    And I deploy the folder `hello` as `shop`
    And I have seen the revision of `shop`
    When I replace that revision of `shop` with the folder `other`
    Then the API answers 201 with `{"name":"shop","path":"/apps/shop/","state":"running","version":2}`
    And `GET /apps/shop/` answers 200 with "other"
    When I replace that revision of `shop` with the folder `hello`
    Then the API answers 409 with `{"error":"`shop` is not the app that was seen: nothing has changed"}`
    And `GET /apps/shop/` answers 200 with "other"

  Scenario: A replacement does not bring back an app that was removed
    Given I deploy the folder `hello` as `shop`
    And I have seen the revision of `shop`
    When I send `DELETE /api/apps/shop`
    And I replace that revision of `shop` with the folder `hello`
    Then the API answers 409 with `{"error":"`shop` is not the app that was seen: nothing has changed"}`
    And `GET /apps/shop/` answers 404 with "there is no app `shop`"
    # It has the same name and version as the one that was seen.
    When I deploy the folder `hello` as `shop`
    And I replace that revision of `shop` with the folder `hello`
    Then the API answers 409 with `{"error":"`shop` is not the app that was seen: nothing has changed"}`

  Scenario: A revision does not come again after a restart
    Given I deploy the folder `hello` as `shop`
    And I have seen the revision of `shop`
    When the server starts again
    And I replace that revision of `shop` with the folder `hello`
    Then the API answers 409 with `{"error":"`shop` is not the app that was seen: nothing has changed"}`

  Scenario: A replacement without a revision is refused
    Given I deploy the folder `hello` as `shop`
    When I send `POST /api/apps/shop/replace`
    Then the API answers 400 with `{"error":"the header `X-NeoCloud-Revision` has to be the `revision` of the app"}`

  Scenario: A new app does not get the source of another one
    When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz"}`
    Then the API answers 200
    When I send `POST /api/apps/shop/create`
    Then the API answers 409 with `{"error":"the name `shop` is taken: nothing has changed"}`

  Scenario: Operators list and remove apps
    Given I deploy the folder `hello` as `shop`
    And I deploy the folder `hello` as `blog`
    When I send `DELETE /api/apps/shop`
    Then the API answers 204 with ``
    And `GET /apps/shop/` answers 404 with "there is no app `shop`"
    When the server starts again
    Then `GET /apps/blog/` answers 200 with "Hello"
    When I send `GET /api/apps`
    Then the API answers 200 with `{"apps":[{"name":"blog","path":"/apps/blog/","state":"running","version":1}]}`
    When I send `DELETE /api/apps/shop`
    Then the API answers 404 with `{"error":"there is no app `shop`"}`

  Scenario: Two apps on one server do not see the data of each other
    Given a file `notes/main.luau` containing:
      """
      local sqlx = require("@sqlx")
      local pool = sqlx.PgPool.connect("postgres://localhost/notes")
      sqlx.raw_sql("CREATE TABLE IF NOT EXISTS notes (note text)"):execute(pool)
      require("@lute/net/server").serve(function(request)
        if request.method == "POST" then
          sqlx.query("INSERT INTO notes VALUES ($1)"):bind(request.body):execute(pool)
        end
        return sqlx.query("SELECT coalesce(string_agg(note, ' '), 'none') FROM notes"):fetch_one(pool):get(0)
      end)
      """
    When I deploy the folder `notes` as `ada`
    And I deploy the folder `notes` as `bob`
    Then `POST /apps/ada/` with the header `X-Kind: note` and the body "pears" answers 200 with "pears"
    And `GET /apps/bob/` answers 200 with "none"
    And `POST /apps/bob/` with the header `X-Kind: note` and the body "plums" answers 200 with "plums"
    And `GET /apps/ada/` answers 200 with "pears"
    When I deploy the folder `notes` as `ada`
    Then `GET /apps/ada/` answers 200 with "pears"

  # Alone, because these look at what happens at a certain time, and a step of another scenario that waits would hold them up.
  @serial
  Scenario: A request that runs is still answered when its app is replaced
    Given a file `slow/main.luau` containing:
      """
      local task = require("@lute/task")
      require("@lute/net/server").serve(function()
        print(string.rep("begun ", 1000))
        task.wait(2)
        return "old"
      end)
      """
    And I deploy the folder `slow` as `shop`
    And a request to `/apps/shop/` is under way
    When I deploy the folder `hello` as `shop`
    Then `GET /apps/shop/` answers 200 with "Hello"
    And that request is answered 200 with "old"

  @serial
  Scenario: An app without room for more bodies leaves the others theirs
    Given I deploy the folder `hello` as `shop`
    And I deploy the folder `hello` as `blog`
    When 8 clients send 8 MiB of a body to `/apps/shop/` and not its end
    Then soon a body sent to `/apps/shop/` is refused with "the app has no room for the body now"
    And `POST /apps/blog/` with the header `X-Kind: note` and the body "pears" answers 200 with "Hello"
    When I deploy the folder `hello` as `news`
    Then the API answers 201 with `{"name":"news","path":"/apps/news/","state":"running","version":1}`
    # A new version has no room of its own.
    When I deploy the folder `hello` as `shop`
    Then soon a body sent to `/apps/shop/` is refused with "the app has no room for the body now"
    When those clients go away
    Then soon `POST /apps/shop/` with a body of 1 byte answers 200

  @serial
  Scenario: An app without room for more answers leaves the others theirs
    Given a file `large/main.luau` containing:
      """
      local large = string.rep("x", 20 * 1024 * 1024)
      require("@lute/net/server").serve(function() return large end)
      """
    And I deploy the folder `large` as `shop`
    And I deploy the folder `large` as `blog`
    When 3 clients ask for `/apps/shop/` and read only the start of the answer
    Then `GET /apps/shop/` answers 503 with "the app has no room for the answer now"
    And `GET /apps/blog/` answers 200 with 20 MiB
    When those clients go away
    Then soon `GET /apps/shop/` with a body of 1 byte answers 200

  @serial
  Scenario Outline: Tasks in the background end with their app
    Given a file `ticks/main.luau` containing:
      """
      local task = require("@lute/task")
      local line = string.rep("tick ", 1000)
      task.spawn(function()
        task.wait(0.1)
        while true do
          print(line)
          <pause>
        end
      end)
      require("@lute/net/server").serve(function() return "ticks" end)
      """
    And I deploy the folder `ticks` as `shop`
    And the app goes on printing
    When <the app ends>
    Then the app stops printing
    And NeoCloud reports no error

    Examples:
      | pause                                                           | the app ends                          |
      | task.wait(0.05)                                                 | I deploy the folder `hello` as `shop` |
      | task.wait(0.05)                                                 | I send `DELETE /api/apps/shop`        |
      | local later = os.clock() + 0.05 repeat until os.clock() > later | I deploy the folder `hello` as `shop` |
      | local later = os.clock() + 0.05 repeat until os.clock() > later | I send `DELETE /api/apps/shop`        |

  @serial
  Scenario Outline: Tasks in the background end with an app that is refused
    Given a file `ticks/main.luau` containing:
      """
      local task = require("@lute/task")
      local line = string.rep("tick ", 1000)
      task.spawn(function()
        task.wait(<start>)
        while true do
          print(line)
          <pause>
        end
      end)
      """
    When I deploy the folder `ticks` as `shop`
    Then the API answers 422 with `{"error":"shop: it has not come to `serve` of `@lute/net/server` in 10 seconds"}`
    And the app has printed
    And the app stops printing
    And NeoCloud reports no error

    Examples:
      | start | pause                                                           |
      | 0     | task.wait(0.05)                                                 |
      | 7     | local later = os.clock() + 0.05 repeat until os.clock() > later |

  Scenario Outline: Nobody gets to the API without the token
    When I send `<request>` with the header `<header>`
    Then the API answers 401 with `{"error":"this needs the token of the server"}`
    And that answer has the header `www-authenticate: Bearer`

    Examples:
      | request                          | header                                                                 |
      | GET /api/apps                    | X-Kind: none                                                           |
      | GET /api/apps                    | Authorization: Bearer wrong                                            |
      | DELETE /api/apps/shop            | Authorization: Bearer                                                  |
      | POST /api/apps/shop/deployments  | Authorization: Basic fixture-api-token-for-neocloud-feature-tests-only |

  Scenario Outline: An app that cannot run changes nothing
    Given I deploy the folder `hello` as `shop`
    And a file `broken/<file>` containing:
      """
      <script>
      """
    When I deploy the folder `broken` as `<name>`
    Then the API answers <status> with `{"error":"<error>"}`
    And `GET /apps/shop/` answers 200 with "Hello"

    Examples:
      | file       | script      | name | status | error                                                                                          |
      | other.luau | print("on") | shop | 422    | shop: there is no `main.luau`                                                                  |
      | main.luau  | error("no") | shop | 422    | shop: ./main.luau:1: no                                                                        |
      | main.luau  | print("on") | shop | 422    | shop: it ended without `serve` of `@lute/net/server`                                           |
      | pears.so   | -           | shop | 422    | shop: NeoCloud loads no native modules, such as `pears.so`                                     |
      | main.luau  | print("on") | Shop | 400    | `Shop` is no name for an app: it takes up to 48 of `a` to `z`, `0` to `9` and `-` between them |

  Scenario: What is no archive is refused
    When I send `POST /api/apps/shop/deployments`
    Then the API answers 422 with `{"error":"shop: this is no `.tar.gz`, or a part of it is missing"}`

  Scenario: A database that does not answer holds up only the change
    Given I deploy the folder `hello` as `shop`
    And something else has locked the database
    When I send `DELETE /api/apps/shop`
    Then the API answers 500 with `{"error":"the database of the server fails: nothing has changed"}`
    And `GET /apps/shop/` answers 200 with "Hello"

  Scenario: An app that no longer runs does not hold up the others
    Given I deploy the folder `hello` as `shop`
    And the database has an app `old` with the script `error("no")`
    When the server starts again
    Then `GET /apps/shop/` answers 200 with "Hello"
    And `GET /apps/old/` answers 502 with "the app does not run"
    And stderr contains "old: ./main.luau:1: no"
    When I send `GET /api/apps`
    Then the API answers 200 with `{"apps":[{"name":"old","path":"/apps/old/","state":"failed","version":1},{"name":"shop","path":"/apps/shop/","state":"running","version":1}]}`

  Scenario Outline: The server does not start without its settings
    When I start the server without `<setting>`
    Then it fails with "<setting> is not set"

    Examples:
      | setting               |
      | NEOCLOUD_DATABASE_URL |
      | NEOCLOUD_API_TOKEN    |
