@neocloud
Feature: Give an app only what it names
  As an app developer
  I want to say in a file what my app needs
  So that it gets that and nothing else, wherever it runs

  An app with a `neocloud.json` at its top is written for `@neocloud/http`, as for the NeoCloud before this one. Without that file, it is [a program for Lute's
  server](024-open-an-app-at-a-url.feature), and nothing here is about it.

  | Field                             | What it is                                                                                             |
  | --------------------------------- | ------------------------------------------------------------------------------------------------------ |
  | `app`                             | The name of the app. `neocloud dev` uses it, and a deployment under another name is refused.           |
  | `entry`                           | The Luau file that runs first, or else `main.luau`. It calls `on_request`, and may wait and return.    |
  | `apis`                            | The modules that the app gets. `neocloud:http` and `@neocloud/http` are the same here and in `require`. |
  | `name`, `version`, `description`  | For people.                                                                                            |

  A file that is broken, or that asks for what this NeoCloud has not, is refused with the reason. It never counts as missing. Without `apis`, an app gets no module.

  The app also gets Luau's own libraries and its own files. `@neocloud`, `@neoc`, `@lute`, `@std`, `@sqlx` and `@rust` are never its own, whatever its `.luaurc` says, and
  only modules of `@neocloud` can be behind them.

  Everyone can read the files in `public/`, at the URL of the app: `public/a/b.js` is at `/apps/NAME/a/b.js`, and `index.html` stands for its folder. The server answers `GET` and
  `HEAD` for them itself, before the app hears of it. All other requests go to the app, with the path as it was sent. No other file can be read from outside. Those in `public/`
  count for the 2,000 files and 8 MiB of an app, and hidden ones are left out.

  Limits:
  - The JSON values of a VM may take 64 MiB beside its own 64 MiB, and may have 127 objects and arrays in each other.
  - The server gives public files no `ETag`, so a browser loads them again each time. It sends no part of a file.

  Background:
    Given a file `shop/neocloud.json` containing:
      """
      { "app": "shop", "apis": ["neocloud:http", "@neocloud/json"] }
      """
    And a file `shop/public/index.html` containing:
      """
      <h1>Shop</h1>
      """
    And a file `shop/public/assets/app.js` containing:
      """
      console.log("shop")
      """
    And a file `shop/notes.txt` containing:
      """
      private
      """
    And a file `shop/stock.luau` containing:
      """
      return { pears = 3 }
      """
    And a file `shop/main.luau` containing:
      """
      local http = require("neocloud:http")
      local json = require("@neocloud/json")
      local stock = require("./stock")

      local routes = {
        ["/api/health"] = function() return { status = "ok" } end,
        ["/api/text"] = function() return "pears" end,
        ["/api/nothing"] = function() return nil end,
        ["/api/empty"] = function() return json.array() end,
        ["/api/stock"] = function(request) return { count = stock[request:param("of")] or 0, query = request.query } end,
        ["/api/kind"] = function(request) return request:header("X-KIND") or "none" end,
        ["/api/made"] = function() return http.response(201, { made = true }, { ["X-Made"] = "yes" }) end,
        ["/api/wrong"] = function() return 5 end,
        ["/api/fails"] = function() error("no pears") end,
        ["/api/endless"] = function() while true do end end,
        ["/api/sent"] = function(request)
          local ok, body = pcall(request.json, request)
          if not ok then
            return http.response(400, { error = "no JSON" })
          end
          body:set("length", request:length())
          return body
        end,
      }

      http.on_request(function(request)
        local route = routes[request.path]
        if route then
          return route(request)
        end
        return http.response(404, { error = `{request.method} {request.path} is not here` })
      end)
      """

  Scenario: An app answers with text, JSON and responses
    When I run `neocloud dev shop`
    Then NeoCloud says that `shop` is at `/apps/shop/`
    And `GET /apps/shop/api/health` answers 200 with "{"status":"ok"}"
    And that answer has the header `content-type: application/json`
    And `GET /apps/shop/api/text` answers 200 with "pears"
    And that answer has the header `content-type: text/plain; charset=utf-8`
    And `GET /apps/shop/api/nothing` answers 204 with ""
    And `GET /apps/shop/api/empty` answers 200 with "[]"
    And `GET /apps/shop/api/made` answers 201 with "{"made":true}"
    And that answer has the header `x-made: yes`
    And `GET /apps/shop/api/other` answers 404 with "{"error":"GET /api/other is not here"}"

  Scenario: An app gets what a request brings
    When I run `neocloud dev shop`
    Then `GET /apps/shop/api/stock?of=pe%61rs` answers 200 with "{"count":3,"query":"of=pe%61rs"}"
    And `POST /apps/shop/api/kind` with the header `X-Kind: fruit` and the body "x" answers 200 with "fruit"
    And `POST /apps/shop/api/sent` with the header `X-Kind: fruit` and the body "{"b":[1,{}],"a":null}" answers 200 with "{"a":null,"b":[1,{}],"length":21}"
    And `POST /apps/shop/api/sent` with the header `X-Kind: fruit` and the body "{" answers 400 with "{"error":"no JSON"}"

  Scenario: Only the server hears why a request has failed
    When I run `neocloud dev shop`
    Then `GET /apps/shop/api/fails` answers 500 with "the app could not answer this request"
    And stderr contains "shop: ./main.luau:14: no pears"
    And `GET /apps/shop/api/wrong` answers 500 with "the app could not answer this request"
    And stderr contains "shop: a handler returns a text, JSON, a response or nil, and not a value of the type number"
    And `GET /apps/shop/api/endless` answers 504 with "the app did not answer in time"
    And `GET /apps/shop/api/text` answers 200 with "pears"

  Scenario: The server answers with the public files and no others
    When I run `neocloud dev shop`
    Then `GET /apps/shop/` answers with the file `shop/public/index.html`
    And that answer has the header `content-type: text/html; charset=utf-8`
    And `GET /apps/shop/index.html?v=1` answers with the file `shop/public/index.html`
    And `GET /apps/shop/assets/%61pp.js` answers with the file `shop/public/assets/app.js`
    And that answer has the header `content-type: text/javascript; charset=utf-8`
    And that answer has the header `x-content-type-options: nosniff`
    And `POST /apps/shop/index.html` with the header `X-Kind: fruit` and the body "x" answers 404 with "{"error":"POST /index.html is not here"}"
    And `GET /apps/shop/neocloud.json` answers 404 with "{"error":"GET /neocloud.json is not here"}"
    And `GET /apps/shop/main.luau` answers 404 with "{"error":"GET /main.luau is not here"}"
    And `GET /apps/shop/notes.txt` answers 404 with "{"error":"GET /notes.txt is not here"}"
    And `GET /apps/shop/../main.luau` answers 404 with "{"error":"GET /../main.luau is not here"}"
    And `GET /apps/shop/%2e%2e/main.luau` answers 404 with "{"error":"GET /%2e%2e/main.luau is not here"}"
    And `GET /apps/shop/assets/..%2f..%2fmain.luau` answers 404 with "{"error":"GET /assets/..%2f..%2fmain.luau is not here"}"

  @postgresql
  Scenario: A deployed app is the same, also after a restart
    Given a server with a database
    When I deploy the folder `shop` as `shop`
    Then the API answers 201 with `{"name":"shop","path":"/apps/shop/","state":"running","version":1}`
    And `GET /apps/shop/` answers with the file `shop/public/index.html`
    And `GET /apps/shop/api/health` answers 200 with "{"status":"ok"}"
    And `GET /apps/shop/neocloud.json` answers 404 with "{"error":"GET /neocloud.json is not here"}"
    When the server starts again
    Then `GET /apps/shop/` answers with the file `shop/public/index.html`
    And `GET /apps/shop/assets/app.js` answers with the file `shop/public/assets/app.js`
    And `GET /apps/shop/api/health` answers 200 with "{"status":"ok"}"
    And `GET /apps/shop/notes.txt` answers 404 with "{"error":"GET /notes.txt is not here"}"

  @postgresql
  Scenario: A version keeps its public files and its modules
    Given a server with a database
    And a file `lute/main.luau` containing:
      """
      require("@lute/net/server").serve(function(request) return `Lute {request.path}` end)
      """
    And a file `lute/public/index.html` containing:
      """
      nobody sees this
      """
    And I deploy the folder `shop` as `shop`
    # To run without a manifest takes a grant of its own.
    And I change the access of `shop` with `{"grant":["legacy"]}`
    When I deploy the folder `lute` as `shop`
    Then `GET /apps/shop/` answers 200 with "Lute /"
    When I go back to version 1 of `shop`
    Then `GET /apps/shop/` answers with the file `shop/public/index.html`
    And `GET /apps/shop/api/health` answers 200 with "{"status":"ok"}"
    When I go back to version 2 of `shop`
    Then `GET /apps/shop/index.html` answers 200 with "Lute /index.html"

  @postgresql
  Scenario: An app is not deployed in place of another
    Given a server with a database
    When I deploy the folder `shop` as `shop-preview`
    Then the API answers 422 with `{"error":"shop-preview: neocloud.json is for the app `shop`"}`
    And `GET /apps/shop-preview/` answers 404 with "there is no app `shop-preview`"

  Scenario Outline: An app gets no module that it does not name
    Given a file `reach/neocloud.json` containing:
      """
      { "apis": ["neocloud:http"] }
      """
    And a file `reach/.luaurc` containing:
      """
      { "aliases": { "lute": "./mine", "neoc": "./mine", "mine": "@lute/net" } }
      """
    And a file `reach/mine/json.luau` containing:
      """
      return {}
      """
    And a file `reach/main.luau` containing:
      """
      require("<module>")
      require("@neocloud/http").on_request(function() return "reached" end)
      """
    When I run `neocloud dev reach`
    Then it fails with "<error>"

    Examples:
      | module                    | error                                                               |
      | neocloud:json             | `@neocloud/json` is not in the `apis` of `neocloud.json`            |
      | @neocloud/cron            | NeoCloud does not offer `@neocloud/cron` to this app                |
      | @neoc/json                | NeoCloud does not offer `@neoc/json` to this app                    |
      | @lute/net/server          | NeoCloud does not offer `@lute/net/server` to this app              |
      | @mine                     | NeoCloud does not offer `@lute/net` to this app                     |
      | @std/json                 | NeoCloud does not offer `@std/json` to this app                     |
      | @sqlx                     | NeoCloud does not offer `@sqlx` to this app                         |
      | @rust/std                 | NeoCloud does not offer `@rust/std` to this app                     |
      | @neocloud-host/server     | @neocloud-host is not a valid alias                                 |
      | @neocloud-platform/http   | @neocloud-platform is not a valid alias                             |

  Scenario Outline: A manifest that asks for something else is refused
    Given a file `refused/neocloud.json` containing:
      """
      <manifest>
      """
    And a file `refused/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return "" end)
      """
    When I run `neocloud dev refused`
    Then it fails with "refused: <error>"

    Examples:
      | manifest                          | error                                                          |
      | {                                 | neocloud.json: EOF while parsing                               |
      | []                                | neocloud.json: it is no JSON object                            |
      | { "apis": ["@neoc/json"] }        | neocloud.json: this NeoCloud does not offer `@neoc/json`       |
      | { "apis": ["@lute/net"] }         | neocloud.json: this NeoCloud does not offer `@lute/net`        |
      | { "exports": { "list": {} } }     | neocloud.json: this NeoCloud does not support `exports`        |
      | { "entry": "../shop/main.luau" }  | neocloud.json: `entry` must be the path of a Luau file         |
      | {}                                | ./main.luau:1: NeoCloud does not offer `@lute/net/server`      |

  Scenario: An app without a handler does not start
    Given a file `quiet/neocloud.json` containing:
      """
      { "apis": ["neocloud:http"] }
      """
    And a file `quiet/main.luau` containing:
      """
      require("neocloud:http")
      """
    When I run `neocloud dev quiet`
    Then it fails with "quiet: it ended without `on_request` of `@neocloud/http`"
