@neocloud @postgresql
Feature: Decide what an app may use
  As an operator
  I want to grant and withdraw what an app asks for, and to set its settings and secrets
  So that no update gets more than I have allowed, and no value is in a release or in a log

  As an app developer
  I want to know what my app still needs
  So that I can ask for it

  | Request                      | What it does                                                                                        |
  | ---------------------------- | --------------------------------------------------------------------------------------------------- |
  | `GET /api/apps/NAME/access`  | Names what the app requests, and its settings and secrets. It gives no values.                      |
  | `POST /api/apps/NAME/access` | Changes them. Answers 200 once the change is in effect, and gives no values either.                 |

  The body of a change has any of `{"grant":["@neocloud/env"],"withdraw":[],"settings":{"MODE":"fast"},"secrets":{"API_KEY":"value"}}`. A value of `null` removes the name.
  The app reads settings and secrets with `get` of `@neocloud/env`, before the `vars` of its `neocloud.json`.

  The first deployment of an app by an operator grants what it requests. A later version that requests more is refused with 409 until an operator grants that, and the one before goes on.
  An app that loses something that it requests stops until it is granted again. All of this belongs to the app and not to a version, so a rollback keeps it.

  An app without a `neocloud.json` requests `legacy`, so an update that leaves the file out needs a grant too. A [test request](041-find-out-why-a-release-fails.feature) to
  a version that lacks a grant is refused with 409. Once the live version gets settings or secrets, a test of it shows only the status of an answer, with `"redacted":true`.
  A version that is not live gets none of them in a test, only the `vars` of its `neocloud.json`, and its answer is shown.

  Secrets need `NEOCLOUD_SECRET_KEY`, which has 64 hexadecimal digits. Nothing that is granted gives an app native code.

  Background:
    Given a file `shop/neocloud.json` containing:
      """
      { "apis": ["@neocloud/http", "@neocloud/env", "@neocloud/log"], "vars": { "MODE": "default" } }
      """
    And a file `shop/main.luau` containing:
      """
      local env = require("@neocloud/env")
      local log = require("@neocloud/log")
      print("starts with", env.get("API_KEY"))
      require("@neocloud/http").on_request(function(request)
        local key = tostring(env.get("API_KEY"))
        if request.path == "/tell" then
          local text = `tells {env.get("MODE")} {key}`
          print(text)
          if warn then
            warn(text)
          end
          log.warn(text, { key = key })
          error(text)
        elseif request.path == "/native" then
          return if pcall(require, "@sqlx") then "native" else "refused"
        end
        return `{env.get("MODE")} {key}`
      end)
      """
    And a server with a database

  Scenario: Apps with the same names of settings stay apart, also after a restart and a rollback
    Given a file `next/neocloud.json` containing:
      """
      { "apis": ["@neocloud/http", "@neocloud/env"], "vars": { "MODE": "default" } }
      """
    And a file `next/main.luau` containing:
      """
      local env = require("@neocloud/env")
      require("@neocloud/http").on_request(function()
        return `next {env.get("MODE")} {env.get("API_KEY")}`
      end)
      """
    And I deploy the folder `shop` as `ada`
    And I deploy the folder `shop` as `bob`
    When I change the access of `ada` with `{"settings":{"MODE":"ada-mode"},"secrets":{"API_KEY":"ada-key"}}`
    Then the API answers 200
    And `GET /apps/ada/` answers 200 with "ada-mode ada-key"
    And `GET /apps/bob/` answers 200 with "default nil"
    When I change the access of `bob` with `{"settings":{"MODE":"bob-mode"},"secrets":{"API_KEY":"bob-key"}}`
    Then the API answers 200
    When the server starts again
    Then `GET /apps/ada/` answers 200 with "ada-mode ada-key"
    And `GET /apps/bob/` answers 200 with "bob-mode bob-key"
    When I deploy the folder `next` as `ada`
    Then `GET /apps/ada/` answers 200 with "next ada-mode ada-key"
    When I change the access of `ada` with `{"secrets":{"API_KEY":"ada-rotated"}}`
    Then the API answers 200
    And `GET /apps/ada/` answers 200 with "next ada-mode ada-rotated"
    When I go back to version 1 of `ada`
    Then `GET /apps/ada/` answers 200 with "ada-mode ada-rotated"
    And `GET /apps/bob/` answers 200 with "bob-mode bob-key"

  Scenario: What is removed is gone, also after a restart
    Given I deploy the folder `shop` as `shop`
    And I change the access of `shop` with `{"settings":{"MODE":"shop-mode"},"secrets":{"API_KEY":"shop-key"}}`
    Then `GET /apps/shop/` answers 200 with "shop-mode shop-key"
    And the access of `shop` names `API_KEY`
    When I change the access of `shop` with `{"settings":{"MODE":null},"secrets":{"API_KEY":null}}`
    Then the API answers 200
    And `GET /apps/shop/` answers 200 with "default nil"
    And the access of `shop` does not name `API_KEY`
    When the server starts again
    Then `GET /apps/shop/` answers 200 with "default nil"

  Scenario: An app that gets the name of a removed one gets none of its values
    Given I deploy the folder `shop` as `shop`
    And I change the access of `shop` with `{"settings":{"MODE":"shop-mode"},"secrets":{"API_KEY":"shop-key"}}`
    When I send `DELETE /api/apps/shop`
    And I deploy the folder `shop` as `shop`
    Then `GET /apps/shop/` answers 200 with "default nil"

  Scenario: An update gets no more than what was granted
    Given a file `wider/neocloud.json` containing:
      """
      { "apis": ["@neocloud/http", "@neocloud/env", "@neocloud/log", "@neocloud/kv"] }
      """
    And a file `wider/main.luau` containing:
      """
      require("@neocloud/kv")
      require("@neocloud/http").on_request(function() return "wider" end)
      """
    And I deploy the folder `shop` as `shop`
    And I deploy the folder `shop` as `other`
    When I deploy the folder `wider` as `shop`
    Then the API answers 409
    And that answer names `@neocloud/kv`
    And `GET /apps/shop/` answers 200 with "default nil"
    And the versions of `shop` are `1 (live)`
    When the server starts again
    Then `GET /apps/shop/` answers 200 with "default nil"
    When I deploy the folder `wider` as `shop`
    Then the API answers 409
    When I change the access of `shop` with `{"grant":["@neocloud/kv"]}`
    Then the API answers 200
    And `GET /apps/shop/` answers 200 with "default nil"
    When I deploy the folder `wider` as `shop`
    Then the API answers 201
    And `GET /apps/shop/` answers 200 with "wider"
    # A grant is for one app.
    When I deploy the folder `wider` as `other`
    Then the API answers 409
    And `GET /apps/other/` answers 200 with "default nil"
    # A rollback does not bring back what was withdrawn.
    When I go back to version 1 of `shop`
    And I change the access of `shop` with `{"withdraw":["@neocloud/kv"]}`
    Then the API answers 200
    And `GET /apps/shop/` answers 200 with "default nil"
    When I go back to version 2 of `shop`
    Then the API answers 409
    And `GET /apps/shop/` answers 200 with "default nil"
    # Nor does a test.
    When I send `POST /api/apps/shop/invoke` with the token and the body `{"version":2}`
    Then the API answers 409
    And that answer does not have "wider"

  Scenario: An update cannot leave out its manifest to get more
    Given a file `lute/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return "lute" end)
      """
    And I deploy the folder `shop` as `shop`
    When I deploy the folder `lute` as `shop`
    Then the API answers 409
    And that answer names `legacy`
    And `GET /apps/shop/` answers 200 with "default nil"
    And the versions of `shop` are `1 (live)`
    When I change the access of `shop` with `{"grant":["legacy"]}`
    Then the API answers 200
    When I deploy the folder `lute` as `shop`
    Then the API answers 201
    And `GET /apps/shop/` answers 200 with "lute"

  Scenario: An app stops when it loses what it needs, until that is granted again
    Given I deploy the folder `shop` as `shop`
    And I deploy the folder `shop` as `other`
    And I change the access of `shop` with `{"secrets":{"API_KEY":"shop-key"}}`
    Then the access of `shop` names `@neocloud/env`
    When I change the access of `shop` with `{"withdraw":["@neocloud/env"]}`
    Then the API answers 200
    And `GET /apps/shop/` is not served
    And `GET /apps/other/` answers 200 with "default nil"
    And the access of `shop` names `@neocloud/env`
    When I send `POST /api/apps/shop/invoke` with the token and the body `{}`
    Then the API answers 409
    When I send `POST /api/apps/shop/invoke` with the token and the body `{"version":1}`
    Then the API answers 409
    When the server starts again
    Then `GET /apps/shop/` is not served
    When I deploy the folder `shop` as `shop`
    Then the API answers 409
    And `GET /apps/shop/` is not served
    When I change the access of `shop` with `{"grant":["@neocloud/env"]}`
    Then the API answers 200
    And `GET /apps/shop/` answers 200 with "default shop-key"

  Scenario: The server tells no value, even if the app does
    Given a file `broken/neocloud.json` containing:
      """
      { "apis": ["@neocloud/http", "@neocloud/env"] }
      """
    And a file `broken/main.luau` containing:
      """
      error(require("@neocloud/env").get("API_KEY"))
      """
    And I deploy the folder `shop` as `shop`
    # Without values, the server does show what the app says.
    Then `GET /apps/shop/tell` answers 500 with "the app could not answer this request"
    And stderr contains "tells default nil"
    When I change the access of `shop` with `{"settings":{"MODE":"mode-5521"},"secrets":{"API_KEY":"first-5521"}}`
    Then the API answers 200
    And `GET /apps/shop/` answers 200 with "mode-5521 first-5521"
    And `GET /apps/shop/tell` answers 500 with "the app could not answer this request"
    And the server tells nobody "mode-5521" of `shop`
    And the server tells nobody "first-5521" of `shop`
    And the database does not have "first-5521"
    When I change the access of `shop` with `{"secrets":{"API_KEY":"second-5521"}}`
    Then `GET /apps/shop/` answers 200 with "mode-5521 second-5521"
    And `GET /apps/shop/tell` answers 500 with "the app could not answer this request"
    When I deploy the folder `broken` as `shop`
    Then the API answers 422
    And that answer does not name `second-5521`
    And the server tells nobody "first-5521" of `shop`
    And the server tells nobody "second-5521" of `shop`
    When the server starts again
    Then `GET /apps/shop/tell` answers 500 with "the app could not answer this request"
    And the server tells nobody "second-5521" of `shop`
    When I deploy the folder `shop` as `shop`
    Then the API answers 201
    And the database does not have "first-5521"
    And the database does not have "second-5521"

  Scenario: Neither logs nor tests of an app show the values of an operator
    Given I deploy the folder `shop` as `shop`
    When I send `POST /api/apps/shop/invoke` with the token and the body `{}`
    Then the API answers 200 with `{"binary":false,"body":"default nil","headers":{"content-type":"text/plain; charset=utf-8"},"live":true,"outcome":"answered","status":200,"truncated":false,"version":1}`
    When I change the access of `shop` with `{"settings":{"MODE":"mode-7734"}}`
    And I send `POST /api/apps/shop/invoke` with the token and the body `{}`
    Then the API answers 200 with `{"live":true,"outcome":"answered","redacted":true,"status":200,"version":1}`
    When I change the access of `shop` with `{"settings":{"MODE":null},"secrets":{"API_KEY":"key-7734"}}`
    And I send `POST /api/apps/shop/invoke` with the token and the body `{}`
    Then the API answers 200 with `{"live":true,"outcome":"answered","redacted":true,"status":200,"version":1}`
    When I change the access of `shop` with `{"settings":{"MODE":"mode-7734"}}`
    And I send `POST /api/apps/shop/invoke` with the token and the body `{"path":"/tell"}`
    Then the API answers 200
    And that answer does not have "-7734"
    # This reads the logs too.
    And the server tells nobody "-7734" of `shop`
    When I send `GET /api/apps/shop/logs`
    Then the API answers 200
    And that answer names `app_error`
    And that answer names `app_warning`
    And that answer does not have "-7734"
    When I deploy the folder `shop` as `shop`
    And I send `POST /api/apps/shop/invoke` with the token and the body `{"version":1}`
    # It is not live, so it gets no values of the operator and there is nothing to hide.
    Then the API answers 200 with `{"binary":false,"body":"default nil","headers":{"content-type":"text/plain; charset=utf-8"},"live":false,"outcome":"answered","status":200,"truncated":false,"version":1}`

  Scenario: The code of an app has no value of an operator
    Given I deploy the folder `shop` as `shop`
    When I change the access of `shop` with `{"settings":{"MODE":"mode-7734"},"secrets":{"API_KEY":"key-7734"}}`
    And I send `GET /api/apps/shop/deployments/1/code`
    Then the API answers 200
    And that answer names `tells {env.get(`
    And that answer does not have "-7734"
    And that answer does not name `neocloud.json`

  Scenario Outline: Native code cannot be granted
    Given I deploy the folder `shop` as `shop`
    When I change the access of `shop` with `{"grant":["<capability>"]}`
    Then the API refuses that
    And `GET /apps/shop/native` answers 200 with "refused"

    Examples:
      | capability |
      | @sqlx      |
      | @rust/std  |
      | native     |

  Scenario Outline: Nobody gets to the access of an app without the token
    Given I deploy the folder `shop` as `shop`
    When I send `<method> /api/apps/shop/access` with the header `X-Kind: none`
    Then the API answers 401

    Examples:
      | method |
      | GET    |
      | POST   |
