@neocloud @postgresql
Feature: Write a client for NeoCloud
  As a client author
  I want one contract that a server keeps
  So that my client works with it

  [The contract](http://pages.beluga-sirius.net/neoc2-docs-9678d1/neocloud-api.html) says what each request to the API of `neocloud serve` does and answers. An operation that the server does not have answers with
  `"code":"unsupported"`, with 404 for a path that it does not have, and 405 and the header `allow` for another method on one that it has. So a client can tell it from an app
  that is not there.

  Scenario: The examples of the contract work as they are written
    Given a server with a database
    When I run the examples of the contract
    Then they print:
      """
      {"name":"contract-example","path":"/apps/contract-example/","state":"running","version":1}
      {"name":"contract-example","path":"/apps/contract-example/","state":"running","version":2}
      {"apps":[{"name":"contract-example","path":"/apps/contract-example/","state":"running","version":2}]}
      {"deployments":[{"deployed_at":"0000-00-00T00:00:00Z","live":true,"live_at":"0000-00-00T00:00:00Z","version":2},{"deployed_at":"0000-00-00T00:00:00Z","live":false,"live_at":"0000-00-00T00:00:00Z","version":1}]}
      {"name":"contract-example","path":"/apps/contract-example/","state":"running","version":1}
      one
      {"error":"contract-example: ./main.luau:1: no"}
      {"error":"there is no version 7 of `contract-example`"}
      this server shows no cluster
      this server has logs
      {"apps":{"failed":0,"running":1,"starting":0},"database":"ok","status":"ok"}
      {"name":"contract-example","path":"/apps/contract-example/","problem":{"at":"0000-00-00T00:00:00Z","event":"deployment_failed","id":4,"level":"error","location":{"file":"main.luau","line":1},"message":"the deployment failed: a script raised an error","reason":"script_error","version":null},"state":"running","version":1}
      {"logs":[{"at":"0000-00-00T00:00:00Z","event":"deployment_failed","id":4,"level":"error","location":{"file":"main.luau","line":1},"message":"the deployment failed: a script raised an error","reason":"script_error","version":null},{"at":"0000-00-00T00:00:00Z","event":"rolled_back","id":3,"level":"info","message":"the version is live again","version":1}]}
      {"apis":null,"deployed_at":"0000-00-00T00:00:00Z","entry":"main.luau","files":[{"bytes":63,"path":"main.luau"}],"live":false,"live_at":"0000-00-00T00:00:00Z","version":2}
      {"files":[{"path":"main.luau","source":"require(\"@lute/net/server\").serve(function() return \"two\" end)\n"}]}
      {"binary":false,"body":"two","headers":{"content-type":"text/html"},"live":false,"outcome":"answered","status":200,"truncated":false,"version":2}

      {"error":"there is no app `contract-example`"}
      it is gone
      """
    And they leave no file behind
    And neither their output nor their errors have the token

  Scenario: The examples leave an app of the same name as it is
    Given a file `mine/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return "mine" end)
      """
    And a server with a database
    And I deploy the folder `mine` as `contract-example`
    When I run the examples of the contract
    Then they stop with "expected 404, and got 200"
    And they leave no file behind
    And neither their output nor their errors have the token
    And `GET /apps/contract-example/` answers 200 with "mine"
    And the versions of `contract-example` are `1 (live)`

  Scenario: The examples clean up when they fail half way
    Given a server with a database
    And something else has locked the database
    When I run the examples of the contract
    Then they fail
    And they leave no file behind
    And neither their output nor their errors have the token
    And `GET /apps/contract-example/` answers 404 with "there is no app `contract-example`"

  Scenario Outline: The examples do not take a network that fails for a refusal
    Given a server with a database
    When I run the examples of the contract, and the network fails at request <request>
    Then they stop with "expected <status>, and got 000"
    And they do not print "it is gone"
    And they leave no file behind
    And neither their output nor their errors have the token

    Examples:
      | refusal                         | request | status |
      | the release that does not start | 8       | 422    |
      | the rollback to version 7       | 9       | 404    |
      | the read of the removed app     | 19      | 404    |

  Scenario: An app lives through everything a client does to it
    Given a file `one/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return "one" end)
      """
    And a file `two/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return "two" end)
      """
    And a file `broken/main.luau` containing:
      """
      error("no")
      """
    And a server with a database
    When I deploy the folder `one` as `shop`
    Then the API answers 201 with `{"name":"shop","path":"/apps/shop/","state":"running","version":1}`
    And `GET /apps/shop/` answers 200 with "one"
    When I deploy the folder `two` as `shop`
    Then the API answers 201 with `{"name":"shop","path":"/apps/shop/","state":"running","version":2}`
    When I deploy the folder `broken` as `shop`
    Then the API answers 422 with `{"error":"shop: ./main.luau:1: no"}`
    And `GET /apps/shop/` answers 200 with "two"
    And the versions of `shop` are `2 (live), 1`
    When I go back to version 3 of `shop`
    Then the API answers 404 with `{"error":"there is no version 3 of `shop`"}`
    When I go back to version 1 of `shop`
    Then the API answers 200 with `{"name":"shop","path":"/apps/shop/","state":"running","version":1}`
    When the server starts again
    Then `GET /apps/shop/` answers 200 with "one"
    And the versions of `shop` are `2, 1 (live)`
    When I send `GET /api/apps`
    Then the API answers 200 with `{"apps":[{"name":"shop","path":"/apps/shop/","state":"running","version":1}]}`
    When I send `DELETE /api/apps/shop`
    Then the API answers 204 with ``
    And `GET /apps/shop/` answers 404 with "there is no app `shop`"
    When I send `GET /api/apps`
    Then the API answers 200 with `{"apps":[]}`
    When I send `GET /api/apps/shop/deployments`
    Then the API answers 404 with `{"error":"there is no app `shop`"}`
    When I go back to version 1 of `shop`
    Then the API answers 404 with `{"error":"there is no app `shop`"}`
    When I send `DELETE /api/apps/shop`
    Then the API answers 404 with `{"error":"there is no app `shop`"}`

  Scenario Outline: An operation that the server does not have is told apart from an app that is not there
    Given a server with a database
    When I send `<request>`
    Then the API answers <status> with `{"code":"unsupported","error":"this server has no `<operation>`"}`
    And that answer has the header `<header>`

    Examples:
      | request                        | status | operation                      | header                         |
      | GET /api/apps/shop/secrets     | 404    | GET /api/apps/shop/secrets     | content-type: application/json |
      | GET /api/cluster?all=true      | 404    | GET /api/cluster               | content-type: application/json |
      | GET /api/                      | 404    | GET /api/                      | content-type: application/json |
      | PUT /api/apps                  | 405    | PUT /api/apps                  | allow: GET,HEAD                |
      | PUT /api/apps/shop             | 405    | PUT /api/apps/shop             | allow: GET,HEAD,DELETE         |
      | PUT /api/apps/shop/deployments | 405    | PUT /api/apps/shop/deployments | allow: GET,HEAD,POST           |

  Scenario Outline: Nobody learns without the token what the server does not have
    Given a server with a database
    When I send `<request>` with the header `X-Kind: none`
    Then the API answers 401 with `{"error":"this needs the token of the server"}`

    Examples:
      | request          |
      | GET /api/cluster |
      | GET /api/        |
      | PUT /api/apps    |

  Scenario: Credentials stay out of what the server says
    Given a file `one/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return "one" end)
      """
    And a file `broken/main.luau` containing:
      """
      error("no")
      """
    And a server with a database
    And I deploy the folder `one` as `shop`
    When I send `GET /api/apps` with the header `Authorization: Bearer guessed`
    Then the API answers 401 with `{"error":"this needs the token of the server"}`
    And that answer has no credential
    When I deploy the folder `broken` as `shop`
    Then the API answers 422 with `{"error":"shop: ./main.luau:1: no"}`
    And that answer has no credential
    When I send `GET /api/apps/shop/logs`
    Then the API answers 200
    And that answer has no credential
    When I send `GET /api/apps/shop/secrets`
    Then the API answers 404 with `{"code":"unsupported","error":"this server has no `GET /api/apps/shop/secrets`"}`
    Given something else has locked the database
    When I send `DELETE /api/apps/shop`
    Then the API answers 500 with `{"error":"the database of the server fails: nothing has changed"}`
    And that answer has no credential
    And stderr contains "database: "
    And what the server has printed has no credential

  Scenario Outline: A server that cannot start says why without the password
    Given `NEOCLOUD_DATABASE_URL` is `<url>`
    When I try to start the server
    Then it fails with "<why>"
    And what the server has printed has no credential

    Examples:
      | url                                             | why                     |
      | postgres://ada:hunter2@127.0.0.1:1/neocloud     | cannot use the database |
      | postgres://ada:hunter2@localhost:port/neocloud  | NEOCLOUD_DATABASE_URL:  |
