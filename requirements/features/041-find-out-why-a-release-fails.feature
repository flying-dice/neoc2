@neocloud @postgresql
Feature: Find out why a release fails
  As an operator
  I want to see how the server and each app are
  So that I know where to look

  As an app developer
  I want to look at a deployment and send it a test request
  So that I can correct a release that fails, without access to the server

  As an automation author
  I want these beside the operations that change something
  So that a script can check what it has done

  | Request                                   | What it does                                                                                    |
  | ----------------------------------------- | ----------------------------------------------------------------------------------------------- |
  | `GET /api/health`                         | Says whether the server reaches its database, and how many apps are in each state.              |
  | `GET /api/capabilities`                   | Lists the operations of the server and its limits.                                              |
  | `GET /api/apps/NAME`                      | Shows an app: its state, its live version, and the last change if that has failed.              |
  | `GET /api/apps/NAME/deployments/VERSION`  | Shows a version that is kept: its times, its modules, and the paths and sizes of its files.     |
  | `GET /api/apps/NAME/deployments/VERSION/code` | Shows the Luau files of that version with their source, and no other file.                  |
  | `GET /api/apps/NAME/logs`                 | Lists what has happened lately, the newest first. `?limit=10` gives fewer.                      |
  | `POST /api/apps/NAME/invoke`              | Sends one request to a version, live or not, and shows the answer.                              |
  | `POST /api/apps/NAME/invoke-isolated`     | Does the same, but never to the live version. Answers 409 if the version is live.               |

  [The contract](http://pages.beluga-sirius.net/neoc2-docs-9678d1/neocloud-api.html#find-out-what-is-wrong) has all fields. The [operations to deploy, list, go back and remove](029-release-and-roll-back-an-app.feature) stay as they are.

  Logs have fixed texts, and at most a file of the app with a line. What an error, a warning or a request says is not in them, since it can have secrets. The text of an error is in
  the answer to the deployment or rollback that fails, as before, and that of anything else on the output of the server.

  A test request goes only to the app in its URL. It brings what the operator writes down, and nothing of the request to the API. Credentials, cookies and the host cannot be set.

  Limits:
  - Logs are in the memory of the server: 50 changes and 50 reports for each app, for the 1,024 apps that changed last. They end with the server and with the app. A deployment that fails
    gets no version, so only the logs have it.
  - A test of the live version is like any other request: what it changes stays, also if the client goes away before the answer. While that version is still starting, a test of it gets 503.
  - A version that is not live starts for the test in one VM, and ends with it. It has no database, its keys and values and its registry are empty and its own, and it publishes nothing outside of them. So one that needs SQL
    to start does not start in a test, although it can go live. One is tested at a time, and its errors are only on the output of the server.
  - A test request has up to 1 MiB, and 256 KiB of the answer are shown. The body of an answer is shown as the app gives it. The values of `set-cookie` are left out.
    If the live version gets [settings or secrets of an operator](042-decide-what-an-app-may-use.feature), only the status of its answer is shown. A version that is not live gets
    none of them in a test, so one that needs them may not start or may answer differently. A version that requests what is not granted is refused with 409.

  Background:
    Given a file `good/main.luau` containing:
      """
      require("@lute/net/server").serve(function(request) return "good " .. request.path end)
      """
    And a file `broken/main.luau` containing:
      """
      local password = "hunter2"
      error("cannot log in with " .. password)
      """
    And a server with a database

  Scenario: A failed deployment is diagnosed, and the recovery is verified
    Given I deploy the folder `good` as `shop`
    When I deploy the folder `broken` as `shop`
    Then the API answers 422
    When I send `GET /api/apps/shop`
    Then the API answers 200, apart from the times, with `{"name":"shop","path":"/apps/shop/","problem":{"at":"0000-00-00T00:00:00Z","event":"deployment_failed","id":2,"level":"error","location":{"file":"main.luau","line":2},"message":"the deployment failed: a script raised an error","reason":"script_error","version":null},"state":"running","version":1}`
    And that answer does not have "hunter2"
    When I send `GET /api/apps/shop/logs`
    Then the API answers 200, apart from the times, with `{"logs":[{"at":"0000-00-00T00:00:00Z","event":"deployment_failed","id":2,"level":"error","location":{"file":"main.luau","line":2},"message":"the deployment failed: a script raised an error","reason":"script_error","version":null},{"at":"0000-00-00T00:00:00Z","event":"deployed","id":1,"level":"info","message":"the version was deployed and is live","version":1}]}`
    And that answer does not have "hunter2"
    Given a file `fixed/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return "fixed" end)
      """
    When I deploy the folder `fixed` as `shop`
    And I send `GET /api/apps/shop`
    Then the API answers 200 with `{"name":"shop","path":"/apps/shop/","problem":null,"state":"running","version":2}`
    When I send `POST /api/apps/shop/invoke` with the token and the body `{}`
    Then the API answers 200 with `{"binary":false,"body":"fixed","headers":{"content-type":"text/html"},"live":true,"outcome":"answered","status":200,"truncated":false,"version":2}`

  Scenario: The first deployment of an app can be diagnosed too
    When I deploy the folder `broken` as `shop`
    Then the API answers 422
    When I send `GET /api/apps/shop`
    Then the API answers 404 with `{"error":"there is no app `shop`"}`
    When I send `GET /api/apps/shop/logs`
    Then the API answers 200, apart from the times, with `{"logs":[{"at":"0000-00-00T00:00:00Z","event":"deployment_failed","id":1,"level":"error","location":{"file":"main.luau","line":2},"message":"the deployment failed: a script raised an error","reason":"script_error","version":null}]}`
    And that answer does not have "hunter2"

  Scenario Outline: Each way to fail has a reason
    Given a file `other/<file>` containing:
      """
      <content>
      """
    When I deploy the folder `other` as `shop`
    Then the API answers 422
    When I send `GET /api/apps/shop/logs`
    Then the API answers 200, apart from the times, with `{"logs":[{"at":"0000-00-00T00:00:00Z","event":"deployment_failed","id":1,"level":"error","message":"the deployment failed: <message>","reason":"<reason>","version":null}]}`

    Examples:
      | file       | content     | reason      | message                                                     |
      | other.luau | print("on") | invalid_app | the archive, its files or its `neocloud.json` are refused   |
      | main.luau  | print("on") | no_handler  | it ended without a handler for requests                     |

  Scenario: An app that does not start with the server says why until it is undone
    Given I deploy the folder `good` as `shop`
    And I deploy the folder `good` as `shop`
    And version 2 of `shop` in the database has the script `error("hunter2")`
    When the server starts again
    Then `GET /apps/shop/` answers 502 with "the app does not run"
    And soon `GET /api/apps/shop` answers, apart from the times, with `{"name":"shop","path":"/apps/shop/","problem":{"at":"0000-00-00T00:00:00Z","event":"start_failed","id":1,"level":"error","location":{"file":"main.luau","line":1},"message":"the version did not start with the server: a script raised an error","reason":"script_error","version":2},"state":"failed","version":2}`
    When I send `GET /api/health`
    Then the API answers 200 with `{"apps":{"failed":1,"running":0,"starting":0},"database":"ok","status":"ok"}`
    When I send `POST /api/apps/shop/invoke` with the token and the body `{}`
    Then the API answers 200 with `{"live":true,"outcome":"not_started","problem":{"location":{"file":"main.luau","line":1},"message":"a script raised an error","reason":"script_error"},"version":2}`
    When I send `POST /api/apps/shop/invoke` with the token and the body `{"version":1,"path":"/a"}`
    Then the API answers 200 with `{"binary":false,"body":"good /a","headers":{"content-type":"text/html"},"live":false,"outcome":"answered","status":200,"truncated":false,"version":1}`
    When I go back to version 1 of `shop`
    And I send `GET /api/apps/shop`
    Then the API answers 200 with `{"name":"shop","path":"/apps/shop/","problem":null,"state":"running","version":1}`

  Scenario: Errors and warnings of a running app are in its logs without their texts
    Given a file `noisy/neocloud.json` containing:
      """
      { "apis": ["neocloud:http", "neocloud:log"], "vars": { "KEY": "hunter2" } }
      """
    And a file `noisy/main.luau` containing:
      """
      local http, log = require("neocloud:http"), require("neocloud:log")
      http.on_request(function(request)
        if request.path == "/warn" then
          log.warn("hunter2", { hunter2 = "hunter2" })
          return "warned"
        end
        error("hunter2 " .. request.query)
      end)
      """
    And I deploy the folder `noisy` as `shop`
    Then `GET /apps/shop/warn` answers 200 with "warned"
    And `GET /apps/shop/fail?hunter2` answers 500 with "the app could not answer this request"
    And soon `GET /api/apps/shop/logs?limit=2` answers, apart from the times, with `{"logs":[{"at":"0000-00-00T00:00:00Z","event":"app_error","id":3,"level":"error","location":{"file":"main.luau","line":7},"message":"the app failed while it ran: a script raised an error","reason":"script_error","version":1},{"at":"0000-00-00T00:00:00Z","event":"app_warning","id":2,"level":"warn","message":"the app gave a warning, which is on the output of the server","version":1}]}`
    And stderr contains "hunter2"
    When I send `GET /api/apps/shop/deployments/1`
    Then the API answers 200
    And that answer does not have "hunter2"

  Scenario: A developer looks at a version without its source
    Given a file `shop/neocloud.json` containing:
      """
      { "apis": ["neocloud:http"] }
      """
    And a file `shop/main.luau` containing:
      """
      require("neocloud:http").on_request(function() return "secret recipe" end)
      """
    And I deploy the folder `shop` as `shop`
    And I change the access of `shop` with `{"grant":["legacy"]}`
    And I deploy the folder `good` as `shop`
    When I send `GET /api/apps/shop/deployments/1`
    Then the API answers 200, apart from the times, with `{"apis":["@neocloud/http"],"deployed_at":"0000-00-00T00:00:00Z","entry":"main.luau","files":[{"bytes":75,"path":"main.luau"},{"bytes":30,"path":"neocloud.json"}],"live":false,"live_at":"0000-00-00T00:00:00Z","version":1}`
    When I send `GET /api/apps/shop/deployments/2`
    Then the API answers 200, apart from the times, with `{"apis":null,"deployed_at":"0000-00-00T00:00:00Z","entry":"main.luau","files":[{"bytes":88,"path":"main.luau"}],"live":true,"live_at":"0000-00-00T00:00:00Z","version":2}`

  Scenario: A developer reads the code of exactly the version that they ask for
    Given a file `shop/neocloud.json` containing:
      """
      { "apis": ["neocloud:http"], "vars": { "KEY": "hunter2" } }
      """
    And a file `shop/main.luau` containing:
      """
      require("neocloud:http").on_request(require("./lib/answer"))
      """
    And a file `shop/lib/answer.luau` containing:
      """
      return function() return "one" end
      """
    And a file `shop/public/index.html` containing:
      """
      <p>a page</p>
      """
    And I deploy the folder `shop` as `shop`
    And a file `shop/lib/answer.luau` containing:
      """
      return function() return "two" end
      """
    And I deploy the folder `shop` as `shop`
    When I send `GET /api/apps/shop/deployments/1/code`
    Then the API answers 200 with `{"files":[{"path":"lib/answer.luau","source":"return function() return \"one\" end\n"},{"path":"main.luau","source":"require(\"neocloud:http\").on_request(require(\"./lib/answer\"))\n"}]}`
    And that answer has the header `cache-control: no-store`
    When I send `GET /api/apps/shop/deployments/2/code`
    Then the API answers 200 with `{"files":[{"path":"lib/answer.luau","source":"return function() return \"two\" end\n"},{"path":"main.luau","source":"require(\"neocloud:http\").on_request(require(\"./lib/answer\"))\n"}]}`
    And that answer has the header `cache-control: no-store`

  Scenario: A test of a version that is not live leaves the live one as it is
    Given a file `desktop/neocloud.json` containing:
      """
      {
        "app": "apps",
        "apis": ["neocloud:http", "neocloud:kv"],
        "resources": { "kv": { "registry": { "share": "*" } } },
        "resource_allowlist": ["kv://apps/registry"]
      }
      """
    And a file `desktop/title.luau` containing:
      """
      return "one"
      """
    And a file `desktop/main.luau` containing:
      """
      local kv = require("neocloud:kv")
      local registry = require("kv://apps/registry")
      local title = require("./title")
      registry:put("apps", { title = title })
      kv.put("title", title)
      require("neocloud:http").on_request(function()
        local entries = registry:list()
        local shown = if entries:len() > 0 then entries:get(1):get("value"):get("title") else "nothing"
        return `{title} shows {shown} and has {kv.get("title")}`
      end)
      """
    And I deploy the folder `desktop` as `apps`
    And a file `desktop/title.luau` containing:
      """
      return "two"
      """
    And I deploy the folder `desktop` as `apps`
    When I send `POST /api/apps/apps/invoke` with the token and the body `{"version":1}`
    Then the API answers 200 with `{"binary":false,"body":"one shows one and has one","headers":{"content-type":"text/plain; charset=utf-8"},"live":false,"outcome":"answered","status":200,"truncated":false,"version":1}`
    And `GET /apps/apps/` answers 200 with "two shows two and has two"
    And the versions of `apps` are `2 (live), 1`

  Scenario: An isolated test never reaches the live version
    Given I deploy the folder `good` as `shop`
    And I deploy the folder `good` as `shop`
    When I send `POST /api/apps/shop/invoke-isolated` with the token and the body `{"version":1,"path":"/a"}`
    Then the API answers 200 with `{"binary":false,"body":"good /a","headers":{"content-type":"text/html"},"live":false,"outcome":"answered","status":200,"truncated":false,"version":1}`
    When I send `POST /api/apps/shop/invoke-isolated` with the token and the body `{"version":2}`
    Then the API answers 409 with `{"error":"this version is live, so it cannot be tested in isolation"}`
    # It was not live when the operator chose it.
    When I go back to version 1 of `shop`
    And I send `POST /api/apps/shop/invoke-isolated` with the token and the body `{"version":1,"path":"/a"}`
    Then the API answers 409 with `{"error":"this version is live, so it cannot be tested in isolation"}`
    When I send `POST /api/apps/shop/invoke-isolated` with the token and the body `{}`
    Then the API answers 400 with `{"error":"an isolated test has to name its `version`"}`

  Scenario: A version that is not live gets no database in a test
    Given a file `notes/neocloud.json` containing:
      """
      { "apis": ["neocloud:http", "neocloud:sql"] }
      """
    And a file `notes/main.luau` containing:
      """
      local http, sql = require("neocloud:http"), require("neocloud:sql")
      sql.exec("CREATE TABLE IF NOT EXISTS notes (note text)")
      http.on_request(function() return "notes" end)
      """
    And I deploy the folder `notes` as `shop`
    And I change the access of `shop` with `{"grant":["legacy"]}`
    And I deploy the folder `good` as `shop`
    When I send `POST /api/apps/shop/invoke` with the token and the body `{"version":1}`
    Then the test reports a script error before version 1 starts
    And `GET /apps/shop/` answers 200 with "good /"

  Scenario: A test request brings what it says and nothing of the operator
    Given a file `echo/neocloud.json` containing:
      """
      { "apis": ["neocloud:http"] }
      """
    And a file `echo/main.luau` containing:
      """
      local http = require("neocloud:http")
      http.on_request(function(request)
        local login = request:header("authorization") or request:header("cookie") or "nobody"
        local text = `{request.method} {request.path} {request.query} {request:header("x-kind")} {request:header("host")} {login} {request:text()}`
        return http.response(201, text, { ["Set-Cookie"] = "session=hunter2" })
      end)
      """
    And I deploy the folder `echo` as `shop`
    When I send `POST /api/apps/shop/invoke` with the token and the body `{"method":"PUT","path":"/a%20b?c=d","headers":{"X-Kind":"fruit"},"body":"pears"}`
    Then the API answers 200 with `{"binary":false,"body":"PUT /a%20b c=d fruit test.invalid nobody pears","headers":{"content-type":"text/plain; charset=utf-8","set-cookie":"[redacted]"},"live":true,"outcome":"answered","status":201,"truncated":false,"version":1}`
    And that answer has no credential

  Scenario: A test shows what a client would get without an answer of the app
    Given a file `odd/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return { status = 42 } end)
      """
    And I deploy the folder `odd` as `shop`
    When I send `POST /api/apps/shop/invoke` with the token and the body `{}`
    Then the API answers 200 with `{"live":true,"outcome":"no_answer","problem":{"message":"the app gave an answer that is not HTTP"},"status":500,"version":1}`

  Scenario Outline: A test shows no body that a client would not get
    Given a file `bare/neocloud.json` containing:
      """
      { "apis": ["neocloud:http"] }
      """
    And a file `bare/main.luau` containing:
      """
      local http = require("neocloud:http")
      http.on_request(function() return http.response(<status>, string.rep("x", 512 * 1024)) end)
      """
    And I deploy the folder `bare` as `shop`
    When I send `POST /api/apps/shop/invoke` with the token and the body `{"method":"<method>"}`
    Then the API answers 200 with `{"binary":false,"body":"","headers":{"content-type":"text/plain; charset=utf-8"},"live":true,"outcome":"answered","status":<status>,"truncated":false,"version":1}`

    Examples:
      | method | status |
      | HEAD   | 200    |
      | GET    | 204    |
      | GET    | 304    |

  Scenario: Large tests have a limit
    Given a file `large/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return string.rep("x", 1024 * 1024) end)
      """
    And I deploy the folder `large` as `shop`
    When I send a test request to `shop` with a body of 512 KiB
    Then the test was answered with the first 256 KiB of more
    When I send a test request to `shop` with a body of 1024 KiB
    Then the API answers 413 with `{"error":"a test request has more than 1 MiB"}`

  Scenario Outline: A test request cannot leave its app or pass for somebody
    Given I deploy the folder `good` as `shop`
    When I send `POST /api/apps/shop/invoke` with the token and the body `<body>`
    Then the API answers 400 with `{"error":"<error>"}`

    Examples:
      | body                                       | error                                                                                                                                      |
      | {"path":"http://127.0.0.1/"}               | `path` has to start with `/`, as behind the name of the app, with at most 4 KiB of visible ASCII characters and no `#`                     |
      | {"url":"http://127.0.0.1/"}                | a test request has no `url`, only `version`, `method`, `path`, `headers` and `body`                                                        |
      | {"headers":{"Host":"127.0.0.1"}}           | a test request cannot have the header `host`                                                                                               |
      | {"headers":{"Authorization":"Bearer x"}}   | a test request cannot have the header `authorization`                                                                                      |
      | {"headers":{"Cookie":"a=b"}}               | a test request cannot have the header `cookie`                                                                                             |
      | {"method":"CONNECT"}                       | `method` has to be one of `GET`, `HEAD`, `POST`, `PUT`, `PATCH`, `DELETE`, `OPTIONS`                                                       |
      | {"version":0}                              | `version` has to be a whole number from 1                                                                                                  |
      | {"version":null}                           | `version` has to be a whole number from 1                                                                                                  |
      | {"url":null}                               | a test request has no `url`, only `version`, `method`, `path`, `headers` and `body`                                                        |
      | []                                         | the body has to be a JSON object                                                                                                          |

  Scenario Outline: What is not there is told apart from what is no name
    Given I deploy the folder `good` as `shop`
    When I send `<request>` with the token and the body `<body>`
    Then the API answers <status> with `{"error":"<error>"}`

    Examples:
      | request                          | body          | status | error                                           |
      | GET /api/apps/blog               |               | 404    | there is no app `blog`                          |
      | GET /api/apps/blog/logs          |               | 404    | there is no app `blog`                          |
      | GET /api/apps/blog/deployments/1 |               | 404    | there is no app `blog`                          |
      | POST /api/apps/blog/invoke       | {}            | 404    | there is no app `blog`                          |
      | GET /api/apps/shop/deployments/7 |               | 404    | there is no version 7 of `shop`                 |
      | POST /api/apps/shop/invoke       | {"version":7} | 404    | there is no version 7 of `shop`                 |
      | POST /api/apps/blog/invoke-isolated | {"version":1} | 404 | there is no app `blog`                          |
      | POST /api/apps/shop/invoke-isolated | {"version":7} | 404 | there is no version 7 of `shop`                 |
      | GET /api/apps/shop/deployments/x |               | 400    | a version is a whole number from 1              |
      | GET /api/apps/shop/logs?limit=0  |               | 400    | `limit` has to be a whole number from 1 to 100  |
      | GET /api/apps/blog/deployments/1/code |          | 404    | there is no app `blog`                          |
      | GET /api/apps/shop/deployments/7/code |          | 404    | there is no version 7 of `shop`                 |
      | GET /api/apps/shop/deployments/x/code |          | 400    | a version is a whole number from 1              |

  Scenario: The logs of an app go with it
    Given I deploy the folder `good` as `shop`
    When I send `DELETE /api/apps/shop`
    Then the API answers 204 with ``
    When I send `GET /api/apps/shop/logs`
    Then the API answers 404 with `{"error":"there is no app `shop`"}`

  Scenario: The server says what it can do
    When I send `GET /api/capabilities`
    Then the API answers 200
    And the server names the operation `GET /api/apps/{app}/logs`
    And the server names the operation `GET /api/apps/{app}/deployments/{version}/code`
    And the server names the operation `POST /api/apps/{app}/deployments`
    And the server names the operation `POST /api/apps/{app}/create`
    And the server names the operation `POST /api/apps/{app}/replace`
    And the server names the operation `POST /api/apps/{app}/invoke`
    And the server names the operation `POST /api/apps/{app}/invoke-isolated`
    And the server names the operation `DELETE /api/apps/{app}`
    And the server has each operation that it names

  Scenario Outline: Nobody reads or tests anything without the token
    Given I deploy the folder `good` as `shop`
    When I send `<request>` with the header `<header>`
    Then the API answers 401 with `{"error":"this needs the token of the server"}`

    Examples:
      | request                          | header                        |
      | GET /api/health                  | X-Kind: none                  |
      | GET /api/capabilities            | X-Kind: none                  |
      | GET /api/apps/shop               | X-Kind: none                  |
      | GET /api/apps/shop/deployments/1 | X-Kind: none                  |
      | GET /api/apps/shop/deployments/1/code | X-Kind: none                  |
      | GET /api/apps/shop/deployments/1/code | Authorization: Bearer guessed |
      | GET /api/apps/shop/logs          | Authorization: Bearer guessed |
      | POST /api/apps/shop/invoke       | Authorization: Bearer guessed |
      | POST /api/apps/shop/invoke-isolated | Authorization: Bearer guessed |
      | POST /api/apps/shop/create       | Authorization: Bearer guessed |
      | POST /api/apps/shop/replace      | Authorization: Bearer guessed |
