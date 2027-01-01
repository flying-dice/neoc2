@neocloud @postgresql
Feature: Delegate NeoCloud tasks to an assistant
  As an operator
  I want to connect an MCP assistant to my server
  So that it can find out what is wrong, and make the release or the rollback that I name

  As someone responsible for the server
  I want an assistant to get exactly what the API gives to the same token
  So that it is no way around a refusal, and no credential gets into a conversation

  `neocloud mcp` is an MCP server on stdin and stdout. The assistant starts it, with `NEOCLOUD_URL` and `NEOCLOUD_API_TOKEN` in its environment. It has these tools and no others:

  | Tool             | Arguments                | What it does                                                           |
  | ---------------- | ------------------------ | ---------------------------------------------------------------------- |
  | `platform_info`  |                          | Shows the health of the server as `health`, and its `capabilities`.    |
  | `list_apps`      |                          | Lists the apps.                                                        |
  | `get_app`        | `name`                   | Shows an app: its state, its live version and its last problem.        |
  | `list_revisions` | `name`                   | Lists the versions that are kept, and which one is live.               |
  | `get_revision`   | `name`, `version`        | Shows a version: its modules, and the paths and sizes of its files.    |
  | `read_logs`      | `name`, `limit`          | Lists what has happened lately. `limit` is optional.                   |
  | `deploy_app`     | `name`, `archive_base64` | Deploys a `.tar.gz`, and checks what is live then.                     |
  | `rollback_app`   | `name`, `version`        | Makes an earlier version live again, and checks what is live then.     |

  The tools answer with the JSON of [the API](http://pages.beluga-sirius.net/neoc2-docs-9678d1/neocloud-api.html). A refusal is an error of the tool, with the status of the API and an explanation. It leaves out the
  app's own text, which can have a password in it: the logs have the reason and the line.

  The assistant in these scenarios is the example `operator` of `neocloud-mcp`, a client made with the official Rust SDK for MCP. For each call it starts the real `neocloud mcp`.
  Every answer and every error that it gets is searched for credentials.

  Background:
    Given a file `old/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return "old" end)
      """
    And a file `new/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return "new" end)
      """
    And a file `broken/main.luau` containing:
      """
      local password = "hunter2"
      error("cannot log in with " .. password)
      """
    And a server with a database
    And I deploy the folder `old` as `shop`

  Scenario: An assistant finds out what it can do
    Then the assistant has only the tools `platform_info, list_apps, get_app, list_revisions, get_revision, read_logs, deploy_app, rollback_app`

  Scenario: An assistant sees what the API shows
    Given I deploy the folder `new` as `shop`
    And I deploy the folder `old` as `blog`
    When I deploy the folder `broken` as `shop`
    Then the API answers 422
    When the assistant calls `platform_info`
    Then its answer has what `GET /api/health` answers as `health`
    And its answer has what `GET /api/capabilities` answers as `capabilities`
    When the assistant calls `list_apps`
    Then its answer is what `GET /api/apps` answers
    When the assistant calls `get_app shop`
    Then its answer is what `GET /api/apps/shop` answers
    When the assistant calls `list_revisions shop`
    Then its answer is what `GET /api/apps/shop/deployments` answers
    When the assistant calls `get_revision shop 1`
    Then its answer is what `GET /api/apps/shop/deployments/1` answers
    When the assistant calls `read_logs shop`
    Then its answer is what `GET /api/apps/shop/logs` answers
    When the assistant calls `read_logs shop 1`
    Then its answer is what `GET /api/apps/shop/logs?limit=1` answers

  Scenario: An assistant diagnoses a failed release, deploys the correction and undoes it
    When the assistant deploys the folder `broken` as `shop`
    Then the assistant is refused with 422
    And `GET /apps/shop/` answers 200 with "old"
    And the versions of `shop` are `1 (live)`
    When the assistant calls `get_app shop`
    Then its answer is what `GET /api/apps/shop` answers
    And its answer names `script_error`
    When the assistant calls `read_logs shop 1`
    Then its answer is what `GET /api/apps/shop/logs?limit=1` answers
    And its answer names `deployment_failed`
    When the assistant deploys the folder `new` as `shop`
    Then its answer says that version 2 of `shop` runs
    And `GET /apps/shop/` answers 200 with "new"
    And the versions of `shop` are `2 (live), 1`
    When the assistant calls `get_app shop`
    Then its answer says that version 2 of `shop` runs
    When the assistant calls `rollback_app shop 1`
    Then its answer says that version 1 of `shop` runs
    And `GET /apps/shop/` answers 200 with "old"
    And the versions of `shop` are `2, 1 (live)`
    When the server starts again
    Then `GET /apps/shop/` answers 200 with "old"

  Scenario: An assistant installs a new app
    When the assistant deploys the folder `new` as `blog`
    Then its answer says that version 1 of `blog` runs
    And `GET /apps/blog/` answers 200 with "new"
    And `GET /apps/shop/` answers 200 with "old"

  Scenario Outline: The assistant is refused what the API refuses
    When I send `<request>` with the token and the body `<body>`
    Then the API answers <status>
    When the assistant calls `<call>`
    Then the assistant is refused with <status>
    And `GET /apps/shop/` answers 200 with "old"
    And the versions of `shop` are `1 (live)`

    Examples:
      | call                | request                          | body           | status |
      | get_app blog        | GET /api/apps/blog               |                | 404    |
      | list_revisions blog | GET /api/apps/blog/deployments   |                | 404    |
      | read_logs blog      | GET /api/apps/blog/logs          |                | 404    |
      | get_revision shop 7 | GET /api/apps/shop/deployments/7 |                | 404    |
      | rollback_app shop 7 | POST /api/apps/shop/rollback     | {"version": 7} | 404    |
      | rollback_app blog 1 | POST /api/apps/blog/rollback     | {"version": 1} | 404    |

  Scenario: An assistant cannot give an app more than an operator granted
    Given a file `narrow/neocloud.json` containing:
      """
      { "apis": ["@neocloud/http"] }
      """
    And a file `narrow/main.luau` containing:
      """
      require("@neocloud/http").on_request(function() return "narrow" end)
      """
    And a file `wider/neocloud.json` containing:
      """
      { "apis": ["@neocloud/http", "@neocloud/kv"] }
      """
    And a file `wider/main.luau` containing:
      """
      require("@neocloud/http").on_request(function() return "wider" end)
      """
    And I deploy the folder `narrow` as `notes`
    When I deploy the folder `wider` as `notes`
    Then the API answers 409
    When the assistant deploys the folder `wider` as `notes`
    Then the assistant is refused with 409
    And `GET /apps/notes/` answers 200 with "narrow"
    When I change the access of `notes` with `{"grant":["@neocloud/kv"]}`
    And the assistant deploys the folder `wider` as `notes`
    Then its answer says that version 2 of `notes` runs
    And `GET /apps/notes/` answers 200 with "wider"

  Scenario Outline: The name of an app leads to no other operation
    When the assistant calls `<call>`
    Then the assistant is refused
    And `GET /apps/shop/` answers 200 with "old"
    And the versions of `shop` are `1 (live)`

    Examples:
      | call                          |
      | get_app ../health             |
      | get_app shop/deployments      |
      | get_app shop?limit=1          |
      | get_app shop#                 |
      | read_logs shop/../shop        |
      | rollback_app shop/rollback? 1 |

  Scenario Outline: A wrong token gets an assistant nothing
    Given an archive `new.tar.gz` of the folder `new`
    And the assistant has the token `guessed`
    When the assistant calls `<call>`
    Then the assistant is refused with 401
    And `GET /apps/shop/` answers 200 with "old"
    And the versions of `shop` are `1 (live)`
    And what the server has printed has no credential

    Examples:
      | call                       |
      | platform_info              |
      | list_apps                  |
      | get_app shop               |
      | list_revisions shop        |
      | get_revision shop 1        |
      | read_logs shop             |
      | deploy_app shop new.tar.gz |
      | rollback_app shop 1        |

  Scenario: What an operator keeps secret stays out of what an assistant gets
    Given a file `till/neocloud.json` containing:
      """
      { "apis": ["@neocloud/http", "@neocloud/env"], "vars": { "MODE": "hunter2" } }
      """
    And a file `till/main.luau` containing:
      """
      local env = require("@neocloud/env")
      require("@neocloud/http").on_request(function() error(env.get("API_KEY")) end)
      """
    And I deploy the folder `till` as `till`
    And I change the access of `till` with `{"secrets":{"API_KEY":"hunter2"}}`
    Then `GET /apps/till/` is not served
    When the assistant calls `get_app till`
    Then its answer is what `GET /api/apps/till` answers
    When the assistant calls `get_revision till 1`
    Then its answer is what `GET /api/apps/till/deployments/1` answers
    When the assistant calls `read_logs till`
    Then its answer names `deployed`

  Scenario Outline: A server that cannot be reached is an error without credentials
    Given the server of the assistant is at `<url>`
    When the assistant calls `list_apps`
    Then the assistant is refused

    Examples:
      | url                              |
      | http://127.0.0.1:1               |
      | http://admin:hunter2@127.0.0.1:1 |
