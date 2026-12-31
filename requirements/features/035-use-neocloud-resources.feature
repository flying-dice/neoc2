@neocloud @postgresql
Feature: Use NeoCloud's resources in an app
  As an app developer
  I want to keep data, show my app on the desktop and read its settings through `@neocloud`
  So that it needs no address, no password and no access to the server

  An app gets these modules if [its `neocloud.json` names them](034-give-an-app-only-what-it-names.feature) in `apis`. They are the same in `neocloud dev` and deployed, except where this says so.

  | Module              | What it has                                                                                                          |
  | ------------------- | -------------------------------------------------------------------------------------------------------------------- |
  | `@neocloud/sql`     | `query`, `exec` and `batch`, for [the app's own database](023-keep-an-apps-data-private.feature). A batch is one transaction. |
  | `@neocloud/kv`      | `get`, `put` and `delete`, for JSON values that only this app has. With `dev`, they end with the server.              |
  | `@neocloud/env`     | `get`, for the `vars` in `neocloud.json`. It never reads the environment of the server, and `vars` are no secrets.    |
  | `@neocloud/log`     | `warn(message, fields)`, which writes a line of JSON with the app and its version to stderr of the server.            |
  | `@neocloud/url`     | `parse`, for the parts of a URL.                                                                                     |
  | `@neocloud/uuid`    | `v4`, for a new random UUID.                                                                                         |
  | `@neocloud/unicode` | `fold`, `graphemes` and `grapheme_count`.                                                                            |

  The registry, `require("kv://apps/registry")`, has what the desktop shows. The app `apps` owns it and says in `share` which apps can use it. Another app must also name it in its
  `resource_allowlist`, and can only `put` an entry under its own name. What a version puts there while it starts counts once that version is live.

  Background:
    Given a file `notes/neocloud.json` containing:
      """
      { "apis": ["neocloud:http", "neocloud:sql"] }
      """
    And a file `notes/main.luau` containing:
      """
      local http = require("neocloud:http")
      local sql = require("neocloud:sql")

      local DOC = "json_build_object('id', id, 'text', body, 'tags', tags)"
      local LIST = "SELECT coalesce(json_agg(" .. DOC .. " ORDER BY id), '[]') AS doc FROM notes"

      -- Each VM does this once, and the lock lets one after the other.
      local is_ready = false
      local function setup()
        if is_ready then
          return
        end
        sql.batch({
          { sql = "SELECT pg_advisory_xact_lock(hashtext('notes'))" },
          { sql = [[
            CREATE TABLE IF NOT EXISTS notes (id serial PRIMARY KEY, body text NOT NULL CHECK (body != ''), tags jsonb NOT NULL);
            CREATE INDEX IF NOT EXISTS notes_tags ON notes USING gin (tags);
          ]] },
        })
        is_ready = true
      end

      local function found(rows)
        local row = rows:get(1)
        return if row then row:get("doc") else http.response(404, { error = "There is no such note." })
      end

      local function insert(note)
        return { sql = "INSERT INTO notes (body, tags) VALUES ($1, $2)", params = { note:get("text"), note:get("tags") } }
      end

      http.on_request(function(request)
        setup()
        local id = string.match(request.path, "^/api/notes/(%d+)$")
        if request.path == "/api/notes" and request.method == "GET" then
          return found(sql.query(LIST))
        elseif request.path == "/api/notes" and request.method == "POST" then
          local statement = insert(request:json())
          local rows = sql.query(statement.sql .. " RETURNING " .. DOC .. " AS doc", statement.params)
          return http.response(201, rows:get(1):get("doc"))
        elseif request.path == "/api/import" and request.method == "POST" then
          local notes, statements = request:json(), {}
          for place = 1, notes:len() do
            table.insert(statements, insert(notes:get(place)))
          end
          table.insert(statements, { sql = LIST, rows = true })
          local ok, results = pcall(sql.batch, statements)
          return if ok then results else http.response(409, { error = "Nothing was imported." })
        elseif id and request.method == "GET" then
          return found(sql.query("SELECT " .. DOC .. " AS doc FROM notes WHERE id = $1", { tonumber(id) }))
        elseif id and request.method == "PUT" then
          local text = request:json():get("text")
          return found(sql.query("UPDATE notes SET body = $2 WHERE id = $1 RETURNING " .. DOC .. " AS doc", { tonumber(id), text }))
        elseif id and request.method == "DELETE" then
          return { deleted = sql.exec("DELETE FROM notes WHERE id = $1", { tonumber(id) }) }
        end
        return http.response(404, { error = "Not found." })
      end)
      """
    And a file `desktop/neocloud.json` containing:
      """
      {
        "app": "apps",
        "apis": ["neocloud:http"],
        "resources": { "kv": { "registry": { "share": "*" } } },
        "resource_allowlist": ["kv://apps/registry"]
      }
      """
    And a file `desktop/main.luau` containing:
      """
      local registry = require("kv://apps/registry")
      require("neocloud:http").on_request(function()
        local entries, shown = registry:list({ limit = 1000 }), {}
        for place = 1, entries:len() do
          local entry = entries:get(place)
          table.insert(shown, entry:get("key") .. ": " .. entry:get("value"):get("title"))
        end
        return table.concat(shown, ", ")
      end)
      """
    And a file `todos/neocloud.json` containing:
      """
      { "app": "todos", "apis": ["neocloud:http"], "resource_allowlist": ["kv://apps/registry"] }
      """
    And a file `todos/main.luau` containing:
      """
      local function publish(name)
        local ok = pcall(function()
          require("kv://apps/registry"):put(name, { title = "Todos", url = "/apps/todos/" })
        end)
        return if ok then "published" else "refused"
      end
      publish("todos")
      require("neocloud:http").on_request(function(request)
        return publish(if request.path == "/as-desktop" then "apps" else "todos")
      end)
      """

  Scenario Outline: Notes are created, read, changed and deleted, and are still there after a restart
    Given <a server>
    When <the app starts>
    Then `GET /apps/notes/api/notes` answers 200 with "[]"
    And `POST /apps/notes/api/notes` with the header `Content-Type: application/json` and the body "{"text":"Pears 🍐","tags":["fruit",{"ripe":true}]}" answers 201 with "{"id":1,"tags":["fruit",{"ripe":true}],"text":"Pears 🍐"}"
    And `POST /apps/notes/api/notes` with the header `Content-Type: application/json` and the body "{"text":"'); DROP TABLE notes; --","tags":[]}" answers 201 with "{"id":2,"tags":[],"text":"'); DROP TABLE notes; --"}"
    And `PUT /apps/notes/api/notes/1` with the header `Content-Type: application/json` and the body "{"text":"Plums"}" answers 200 with "{"id":1,"tags":["fruit",{"ripe":true}],"text":"Plums"}"
    And `DELETE /apps/notes/api/notes/2` with the header `Content-Type: application/json` and the body "{}" answers 200 with "{"deleted":1}"
    And `GET /apps/notes/api/notes/2` answers 404 with "{"error":"There is no such note."}"
    When <it starts again>
    Then `GET /apps/notes/api/notes` answers 200 with "[{"id":1,"tags":["fruit",{"ripe":true}],"text":"Plums"}]"

    Examples:
      | a server                 | the app starts                         | it starts again            |
      | a PostgreSQL for apps    | I run `neocloud dev notes`             | I run `neocloud dev notes` |
      | a server with a database | I deploy the folder `notes` as `notes` | the server starts again    |

  Scenario: A batch is kept as a whole or not at all
    Given a server with a database
    When I deploy the folder `notes` as `notes`
    Then `POST /apps/notes/api/import` with the header `Content-Type: application/json` and the body "[{"text":"Pears","tags":[]},{"text":"","tags":[]}]" answers 409 with "{"error":"Nothing was imported."}"
    And `GET /apps/notes/api/notes` answers 200 with "[]"
    # The numbers of the first try are used up.
    And `POST /apps/notes/api/import` with the header `Content-Type: application/json` and the body "[{"text":"Pears","tags":[{"of":["Ada"]}]}]" answers 200 with "[{"rows_affected":1},{"rows":[{"doc":[{"id":3,"tags":[{"of":["Ada"]}],"text":"Pears"}]}]}]"

  Scenario: A number that Luau may have rounded is no `bigint`, and an integer in a JSON handle is
    Given a file `numbers/neocloud.json` containing:
      """
      { "apis": ["neocloud:http", "neocloud:json", "neocloud:sql"] }
      """
    And a file `numbers/main.luau` containing:
      """
      local http = require("neocloud:http")
      local json = require("neocloud:json")
      local sql = require("neocloud:sql")

      local SQL = "SELECT $1::bigint AS id"
      -- Each gives what it has found as a text.
      local ways = {
        query = function(params)
          return json.encode(sql.query(SQL, params))
        end,
        exec = function(params)
          return tostring(sql.exec(SQL, params))
        end,
        batch = function(params)
          return json.encode(sql.batch({ { sql = SQL, params = params, rows = true } }):get(1):get("rows"))
        end,
      }

      http.on_request(function()
        local wrong = {}
        local function check(is_right, what)
          if not is_right then
            table.insert(wrong, what)
          end
        end
        for way, run in ways do
          local function takes(params, integer)
            local ok, result = pcall(run, params)
            local expected = if way == "exec" then "1" else '[{"id":' .. integer .. "}]"
            check(ok and result == expected, way .. " " .. integer .. ": " .. tostring(result))
          end
          for _, sign in { 1, -1 } do
            for _, size in { 2 ^ 53, 2 ^ 53 + 2, 2 ^ 60, 2 ^ 63 } do
              local ok, problem = pcall(run, { sign * size })
              local is_refused = not ok and string.find(tostring(problem), "a whole number that a script has exactly", 1, true)
              check(is_refused, way .. " took " .. sign * size)
            end
            takes({ sign * 7 }, string.format("%d", sign * 7))
            takes({ sign * (2 ^ 53 - 1) }, string.format("%d", sign * (2 ^ 53 - 1)))
          end
          for _, integer in {
            "9007199254740992", "-9007199254740992", "9007199254740993", "-9007199254740993", "9223372036854775807", "-9223372036854775808",
          } do
            takes(json.decode("[" .. integer .. "]"), integer)
          end
        end
        -- Other types take the same numbers as before.
        for _, number in { 2 ^ 53, -(2 ^ 53), 2 ^ 53 + 2, 2 ^ 63 } do
          local is_same = string.format("SELECT $1::float8 = '%.0f'::float8 AS v", number)
          check(sql.query(is_same, { number }):get(1):get("v"), "float8 " .. number)
          for _, value in { number, { id = number } } do
            local text = sql.query("SELECT $1::json::text AS v", { value }):get(1):get("v")
            check(text == json.encode(value), "json " .. text)
          end
        end
        return "wrong: " .. table.concat(wrong, ", ")
      end)
      """
    And a PostgreSQL for apps
    When I run `neocloud dev numbers`
    Then `GET /apps/numbers/` answers 200 with "wrong: "

  Scenario: An app neither sees nor changes the rows of another
    Given a server with a database
    When I deploy the folder `notes` as `ada`
    And I deploy the folder `notes` as `bob`
    Then `POST /apps/ada/api/notes` with the header `Content-Type: application/json` and the body "{"text":"Pears","tags":[]}" answers 201 with "{"id":1,"tags":[],"text":"Pears"}"
    And `GET /apps/bob/api/notes` answers 200 with "[]"
    And `PUT /apps/bob/api/notes/1` with the header `Content-Type: application/json` and the body "{"text":"Plums"}" answers 404 with "{"error":"There is no such note."}"
    And `DELETE /apps/bob/api/notes/1` with the header `Content-Type: application/json` and the body "{}" answers 200 with "{"deleted":0}"
    And `GET /apps/ada/api/notes` answers 200 with "[{"id":1,"tags":[],"text":"Pears"}]"

  Scenario: An app keeps values by key, and no other app gets them
    Given a file `pictures/neocloud.json` containing:
      """
      { "apis": ["neocloud:http", "neocloud:kv"] }
      """
    And a file `pictures/main.luau` containing:
      """
      local http = require("neocloud:http")
      local kv = require("neocloud:kv")
      http.on_request(function(request)
        local key = string.sub(request.path, 2)
        if request.method == "PUT" then
          kv.put(key, request:json())
        elseif request.method == "DELETE" then
          return { deleted = kv.delete(key) }
        end
        local value = kv.get(key)
        return if value == nil then http.response(404, "nothing") else value
      end)
      """
    And a server with a database
    When I deploy the folder `pictures` as `ada`
    And I deploy the folder `pictures` as `bob`
    Then `PUT /apps/ada/cat` with the header `Content-Type: application/json` and the body "{"sizes":[1,{"wide":null}]}" answers 200 with "{"sizes":[1,{"wide":null}]}"
    And `GET /apps/bob/cat` answers 404 with "nothing"
    And `DELETE /apps/bob/cat` with the header `Content-Type: application/json` and the body "{}" answers 200 with "{"deleted":false}"
    When I deploy the folder `pictures` as `ada`
    And the server starts again
    Then `GET /apps/ada/cat` answers 200 with "{"sizes":[1,{"wide":null}]}"
    And `DELETE /apps/ada/cat` with the header `Content-Type: application/json` and the body "{}" answers 200 with "{"deleted":true}"
    And `GET /apps/ada/cat` answers 404 with "nothing"

  Scenario: An app is on the desktop once, however often it publishes itself
    Given a server with a database
    And I deploy the folder `desktop` as `apps`
    Then `GET /apps/apps/` answers 200 with ""
    Given I deploy the folder `todos` as `todos` 2 times
    Then 3 times `GET /apps/todos/` answers 200 with "published"
    And `GET /apps/apps/` answers 200 with "todos: Todos"
    And `GET /apps/todos/as-desktop` answers 200 with "refused"
    When the server starts again
    Then `GET /apps/apps/` answers 200 with "todos: Todos"

  Scenario Outline: The registry is only for apps that its owner and their own manifest name
    Given a file `desktop/neocloud.json` containing:
      """
      {
        "app": "apps",
        "apis": ["neocloud:http"],
        "resources": { "kv": { "registry": { "share": <share> } } },
        "resource_allowlist": ["kv://apps/registry"]
      }
      """
    And a file `todos/neocloud.json` containing:
      """
      { "app": "todos", "apis": ["neocloud:http"], "resource_allowlist": <allowlist> }
      """
    And a server with a database
    When I deploy the folder `desktop` as `apps`
    And I deploy the folder `todos` as `todos`
    Then `GET /apps/todos/` answers 200 with "<answer>"
    And `GET /apps/apps/` answers 200 with "<shown>"

    Examples:
      | share     | allowlist              | answer    | shown        |
      | ["todos"] | ["kv://apps/registry"] | published | todos: Todos |
      | ["notes"] | ["kv://apps/registry"] | refused   |              |
      | "*"       | []                     | refused   |              |

  Scenario: A deployment that fails leaves the entry of the live version
    Given a file `broken/neocloud.json` containing:
      """
      { "app": "todos", "apis": ["neocloud:http"], "resource_allowlist": ["kv://apps/registry"] }
      """
    And a file `broken/main.luau` containing:
      """
      local registry = require("kv://apps/registry")
      registry:put("todos", { title = "Broken" })
      error("no")
      """
    And a server with a database
    And I deploy the folder `desktop` as `apps`
    And I deploy the folder `todos` as `todos`
    When I deploy the folder `broken` as `todos`
    Then the API answers 422 with `{"error":"todos: ./main.luau:3: no"}`
    And `GET /apps/apps/` answers 200 with "todos: Todos"
    And `GET /apps/todos/` answers 200 with "published"

  Scenario Outline: An app reads its own settings, and its warnings say which app they are from
    Given a file `pages/neocloud.json` containing:
      """
      {
        "app": "pages",
        "version": "1.2.0",
        "apis": ["neocloud:http", "neocloud:env", "neocloud:log"],
        "vars": { "NAMESPACE": "main" }
      }
      """
    And a file `pages/main.luau` containing:
      """
      local env = require("neocloud:env")
      local log = require("@neocloud/log")
      require("neocloud:http").on_request(function()
        log.warn("could not list the sites", { status = 409, error = "in use" })
        local settings = {}
        -- The server has all but the first in its environment.
        for _, name in { "NAMESPACE", "PATH", "NEOCLOUD_LISTEN", "NEOCLOUD_DATABASE_URL" } do
          table.insert(settings, tostring(env.get(name)))
        end
        return table.concat(settings, " ")
      end)
      """
    And <a server>
    When <the app starts>
    Then `GET /apps/pages/` answers 200 with "main nil nil nil"
    And stderr contains "{"app":"pages","deployment":1,"fields":{"error":"in use","status":"409"},"level":"warn","message":"could not list the sites","version":"1.2.0"}"

    Examples:
      | a server                 | the app starts                         |
      | a PostgreSQL for apps    | I run `neocloud dev pages`             |
      | a server with a database | I deploy the folder `pages` as `pages` |

  Scenario: An app checks addresses, makes UUIDs and counts what people see as characters
    Given a file `texts/neocloud.json` containing:
      """
      { "apis": ["neocloud:http", "neocloud:url", "neocloud:uuid", "neocloud:unicode"] }
      """
    And a file `texts/main.luau` containing:
      """
      local url = require("neocloud:url")
      local uuid = require("neocloud:uuid")
      local unicode = require("neocloud:unicode")
      local routes = {
        ["/url"] = function(text)
          local parts = url.parse(text)
          return if parts then { href = parts.href, host = parts.host, query = parts.query } else "no URL"
        end,
        ["/uuid"] = function()
          local id = uuid.v4()
          local is_v4 = #id == 36 and string.match(id, "^%x+%-%x+%-4%x+%-[89ab]%x+%-%x+$") ~= nil
          return { is_v4 = is_v4, is_new = id ~= uuid.v4() }
        end,
        ["/unicode"] = function(text)
          local parts = unicode.graphemes(text)
          return { count = unicode.grapheme_count(text), folded = unicode.fold(text), last = parts[#parts] }
        end,
      }
      require("neocloud:http").on_request(function(request)
        return routes[request.path](request:text())
      end)
      """
    When I run `neocloud dev texts`
    Then `POST /apps/texts/url` with the header `Content-Type: text/plain` and the body "WSS://Agents.Example.test:443/a/../acp?key=1" answers 200 with "{"host":"agents.example.test","href":"wss://agents.example.test/acp?key=1","query":"key=1"}"
    And `POST /apps/texts/url` with the header `Content-Type: text/plain` and the body "/acp" answers 200 with "no URL"
    And `GET /apps/texts/uuid` answers 200 with "{"is_new":true,"is_v4":true}"
    And `POST /apps/texts/unicode` with the header `Content-Type: text/plain` and the body "Straße 🇬🇧" answers 200 with "{"count":8,"folded":"strasse 🇬🇧","last":"🇬🇧"}"

  Scenario Outline: Neither raw packages nor resources that an app does not name are there
    Given a file `reach/neocloud.json` containing:
      """
      { "apis": ["neocloud:http"] }
      """
    And a file `reach/main.luau` containing:
      """
      local not_refused = {}
      local function check(reason, names)
        for _, name in names do
          local ok, problem = pcall(require, name)
          if ok or not string.find(tostring(problem), reason, 1, true) then
            table.insert(not_refused, name)
          end
        end
      end
      check("NeoCloud does not offer", { "@neoc/json", "@lute/net", "@lute/net/server", "@std/json", "@rust/std", "@sqlx" })
      check("is not in the `apis`", { "neocloud:sql", "@neocloud/kv", "@neocloud/env" })
      require("neocloud:http").on_request(function()
        return "not refused: " .. table.concat(not_refused, " ")
      end)
      """
    And <a server>
    When <the app starts>
    Then `GET /apps/reach/` answers 200 with "not refused: "

    Examples:
      | a server                 | the app starts                         |
      | a PostgreSQL for apps    | I run `neocloud dev reach`             |
      | a server with a database | I deploy the folder `reach` as `reach` |
