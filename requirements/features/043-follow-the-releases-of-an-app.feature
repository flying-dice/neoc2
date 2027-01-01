@neocloud @postgresql
Feature: Follow the releases of an app
  As an operator
  I want to install a published app and decide how it gets its updates
  So that a new release never takes over before I can trust it

  An app can have a source: a repository on GitHub, and the name of the `.tar.gz` in its releases. A release that arrives is the candidate, and the live version goes on until
  the candidate may take over. All requests need the token of the server.

  | Request                       | What it does                                                                                                      |
  | ----------------------------- | ----------------------------------------------------------------------------------------------------------------- |
  | `GET /api/apps/NAME/source`   | Shows the source, the live release, the candidate with what it asks for and why it is held, and the last problem. |
  | `POST /api/apps/NAME/source`  | Sets the whole source. `pinned` is a tag or `null`, and `resume` ends the pause after a rollback.                 |
  | `POST /api/apps/NAME/sync`    | Takes the archive in the body as the release `tag` of `repository` and `asset`, as from CI.                       |
  | `POST /api/apps/NAME/preview` | Lets the candidate answer one `GET` of `path`, without the data of the app.                                       |
  | `POST /api/apps/NAME/promote` | Makes the candidate live. Names its `repository`, `asset`, `tag` and `sha256`, and in `grant` all it asks for.    |

  The first release of a source always waits for a promotion. Later ones take over by themselves if `automatic` is true. `held_for` says why one does not:

  | Reason         | What it means                                          |
  | -------------- | ------------------------------------------------------ |
  | `new_source`   | No release of this source was promoted yet.            |
  | `manual`       | `automatic` is false, or a newer one arrived since.    |
  | `more_grants`  | It asks for more than the live version has.            |
  | `rolled_back`  | An operator went back to another version.              |
  | `tried_before` | It was live before, or did not start.                  |

  [What an operator grants and sets](042-decide-what-an-app-may-use.feature) is for the live version. A preview gets no settings or secrets, and only a promotion brings back a grant
  that was withdrawn. `DELETE /api/apps/NAME` also deletes the source with its candidate, even if no release was ever live.

  Background:
    Given a release `v1` that asks for `@neocloud/http`
    And a release `v2` that asks for `@neocloud/http`
    And a release `v3` that asks for `@neocloud/http`
    And a server with a database
    When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":null}`
    Then the API answers 200
    When I sync the folder `v1` as release `v1` of `shop`
    Then the API answers 200

  Rule: The first release waits for an operator

    Scenario: An operator inspects, previews and installs an app
      Then the source of `shop` has `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":null,"paused":false,"live":null,"problem":null}`
      And the source of `shop` has `{"candidate":{"tag":"v1","requested_grants":["@neocloud/http"],"held_for":["new_source","more_grants"]}}`
      And `GET /apps/shop/` answers 404 with "there is no app `shop`"
      When I send `POST /api/apps/shop/preview` with the token and the body `{"path":"/"}`
      Then the preview of `shop` has `{"tag":"v1","outcome":"answered","status":200,"body":"v1"}`
      And `GET /apps/shop/` answers 404 with "there is no app `shop`"
      When I promote `v1` of `shop` with `@neocloud/http`
      Then the API answers 200
      And `GET /apps/shop/` answers 200 with "v1"
      And the source of `shop` has `{"live":"v1","candidate":null}`

    Scenario: A promotion is only for the content that the operator has seen
      When I send `POST /api/apps/shop/promote` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","tag":"v1","sha256":"0000000000000000000000000000000000000000000000000000000000000000","grant":["@neocloud/http"]}`
      Then the API answers 409
      When I promote `v2` of `shop` with `@neocloud/http`
      Then the API answers 409
      And `GET /apps/shop/` answers 404 with "there is no app `shop`"

    Scenario: A promotion is only for the source that the operator has seen
      When I promote `v1` of `shop` with `@neocloud/http` from `flying-dice/shop` and `other.tar.gz`
      Then the API answers 409
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/mirror","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      # The same archive under the same tag.
      And I sync the folder `v1` as release `v1` of `shop` from `flying-dice/mirror`
      And I promote `v1` of `shop` with `@neocloud/http` from `flying-dice/shop` and `shop.tar.gz`
      Then the API answers 409
      And `GET /apps/shop/` answers 404 with "there is no app `shop`"
      And the source of `shop` has `{"live":null,"candidate":{"tag":"v1","approved":false}}`
      When I promote `v1` of `shop` with `@neocloud/http`
      Then the API answers 200
      And `GET /apps/shop/` answers 200 with "v1"

    Scenario Outline: A promotion without its <field> is refused
      When I send `POST /api/apps/shop/promote` with the token and the body `{<given>,"tag":"v1","sha256":"0000000000000000000000000000000000000000000000000000000000000000","grant":["@neocloud/http"]}`
      Then the API answers 400

      Examples:
        | field      | given                           |
        | repository | "asset":"shop.tar.gz"           |
        | asset      | "repository":"flying-dice/shop" |

    Scenario: An app that was deployed by hand shows only what a release asks for in addition
      Given a file `v3/neocloud.json` containing:
        """
        { "apis": ["@neocloud/http", "@neocloud/kv"] }
        """
      When I deploy the folder `v1` as `blog`
      Then the API answers 201
      When I send `POST /api/apps/blog/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      And I sync the folder `v2` as release `v2` of `blog`
      Then the source of `blog` has `{"live":null,"candidate":{"tag":"v2","new_grants":[],"held_for":["new_source"]}}`
      When I sync the folder `v3` as release `v3` of `blog`
      Then the source of `blog` has `{"live":null,"candidate":{"tag":"v3","new_grants":["@neocloud/kv"],"held_for":["new_source","more_grants"]}}`
      And `GET /apps/blog/` answers 200 with "v1"

    Scenario: A deletion takes the source, the candidate and the logs, even if the app was never live
      Given a file `v2/main.luau` containing:
        """
        error("no")
        """
      When I sync the folder `v2` as release `v2` of `shop`
      And I promote `v2` of `shop` with `@neocloud/http`
      Then the API answers 422
      When I send `GET /api/apps/shop/logs`
      Then the API answers 200
      When I send `DELETE /api/apps/shop`
      Then the API answers 204
      When I send `GET /api/apps/shop/logs`
      Then the API answers 404 with `{"error":"there is no app `shop`"}`
      When I send `GET /api/apps/shop/source`
      Then the API answers 404 with `{"error":"the app has no source of releases"}`
      When I send `DELETE /api/apps/shop`
      Then the API answers 404 with `{"error":"there is no app `shop`"}`
      When the server starts again
      And I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      Then the source of `shop` has `{"live":null,"candidate":null}`

    Scenario Outline: Nobody without the token reaches the source
      When I send `<request>` with the header `Authorization: Bearer other`
      Then the API answers 401 with `{"error":"this needs the token of the server"}`

      Examples:
        | request                                                                         |
        | GET /api/apps/shop/source                                                       |
        | POST /api/apps/shop/source                                                      |
        | POST /api/apps/shop/sync?repository=flying-dice/shop&asset=shop.tar.gz&tag=v2   |
        | POST /api/apps/shop/preview                                                     |
        | POST /api/apps/shop/promote                                                     |

  Rule: The last working release stays live until an update may take over

    Background:
      When I promote `v1` of `shop` with `@neocloud/http`
      Then the API answers 200

    Scenario: A new release is deployed once, however often it is announced
      When I sync the folder `v2` as release `v2` of `shop` 4 times at once
      Then `GET /apps/shop/` answers 200 with "v2"
      When the server starts again
      And I sync the folder `v2` as release `v2` of `shop`
      And I sync the folder `v1` as release `v1` of `shop`
      Then `GET /apps/shop/` answers 200 with "v2"
      And the source of `shop` has `{"live":"v2","candidate":null,"problem":null}`
      And the versions of `shop` are `2 (live), 1`

    Scenario: An older release that is announced again does not replace a newer one
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":false,"pinned":null}`
      And I sync the folder `v2` as release `v2` of `shop`
      And I sync the folder `v3` as release `v3` of `shop`
      And I sync the folder `v2` as release `v2` of `shop`
      Then the API answers 200
      And the source of `shop` has `{"live":"v1","candidate":{"tag":"v3"}}`
      When I promote `v3` of `shop` with `@neocloud/http`
      And I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      And I sync the folder `v2` as release `v2` of `shop`
      Then the API answers 200
      And the source of `shop` has `{"live":"v3","candidate":null,"problem":null}`
      And `GET /apps/shop/` answers 200 with "v3"

    Scenario: A release that a pin has dropped can come back
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":false,"pinned":null}`
      And I sync the folder `v2` as release `v2` of `shop`
      And I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":false,"pinned":"v1"}`
      Then the source of `shop` has `{"live":"v1","candidate":null}`
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      And I sync the folder `v2` as release `v2` of `shop`
      Then `GET /apps/shop/` answers 200 with "v2"

    Scenario: A release that a pin has dropped for a hotfix comes back only with a promotion
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":false,"pinned":null}`
      And I sync the folder `v2` as release `v2` of `shop`
      And I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":"v3"}`
      And I sync the folder `v3` as release `v3` of `shop`
      Then `GET /apps/shop/` answers 200 with "v3"
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      And the server starts again
      And I sync the folder `v2` as release `v2` of `shop`
      Then the API answers 200
      And the source of `shop` has `{"automatic":true,"live":"v3","candidate":{"tag":"v2","held_for":["manual"]}}`
      And `GET /apps/shop/` answers 200 with "v3"
      When I promote `v2` of `shop` with `@neocloud/http`
      Then the API answers 200
      When the server starts again
      And I sync the folder `v3` as release `v3` of `shop`
      And I sync the folder `v2` as release `v2` of `shop`
      Then the source of `shop` has `{"live":"v2","candidate":null,"problem":null}`
      And `GET /apps/shop/` answers 200 with "v2"
      And the versions of `shop` are `3 (live), 2, 1`

    Scenario: Manual updates wait for a promotion
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":false,"pinned":null}`
      And I sync the folder `v2` as release `v2` of `shop`
      Then the source of `shop` has `{"automatic":false,"live":"v1","candidate":{"tag":"v2","held_for":["manual"]}}`
      And `GET /apps/shop/` answers 200 with "v1"
      When I promote `v2` of `shop` with `@neocloud/http`
      Then `GET /apps/shop/` answers 200 with "v2"

    Scenario: A failed sync changes nothing, and the release can be sent again
      When I send `POST /api/apps/shop/sync?repository=flying-dice/shop&asset=shop.tar.gz&tag=v2` with the token and the body `no archive`
      Then the API refuses it
      And the source of `shop` has `{"live":"v1","candidate":null,"problem":"bad_archive"}`
      And `GET /apps/shop/` answers 200 with "v1"
      When I sync the folder `v2` as release `v2` of `shop`
      Then `GET /apps/shop/` answers 200 with "v2"
      And the source of `shop` has `{"live":"v2","problem":null}`
      And the versions of `shop` are `2 (live), 1`

    Scenario: A release that does not start is not tried again by itself
      Given a file `v2/main.luau` containing:
        """
        error("no")
        """
      When I sync the folder `v2` as release `v2` of `shop`
      And I sync the folder `v2` as release `v2` of `shop`
      Then the source of `shop` has `{"live":"v1","problem":"did_not_start","candidate":{"tag":"v2","held_for":["tried_before"]}}`
      And `GET /apps/shop/` answers 200 with "v1"
      And the versions of `shop` are `1 (live)`
      When I sync the folder `v3` as release `v3` of `shop`
      Then `GET /apps/shop/` answers 200 with "v3"

    Scenario: A release keeps its content
      When I sync the folder `v2` as release `v1` of `shop`
      Then the API refuses it
      And the source of `shop` has `{"live":"v1","candidate":null,"problem":"tag_replaced"}`
      And `GET /apps/shop/` answers 200 with "v1"

    Scenario: An update that asks for more waits, also after a restart
      Given a file `v2/neocloud.json` containing:
        """
        { "apis": ["@neocloud/http", "@neocloud/kv"] }
        """
      When I sync the folder `v2` as release `v2` of `shop`
      And the server starts again
      And I sync the folder `v2` as release `v2` of `shop`
      Then the source of `shop` has `{"live":"v1","candidate":{"tag":"v2","new_grants":["@neocloud/kv"],"held_for":["more_grants"]}}`
      And `GET /apps/shop/` answers 200 with "v1"
      When I promote `v2` of `shop` with `@neocloud/http`
      Then the API refuses it
      And `GET /apps/shop/` answers 200 with "v1"
      When I promote `v2` of `shop` with `@neocloud/http, @neocloud/kv`
      Then the API answers 200
      And `GET /apps/shop/` answers 200 with "v2"
      And the versions of `shop` are `2 (live), 1`

    Scenario: An automatic update does not bring back a grant that was withdrawn
      When I change the access of `shop` with `{"withdraw":["@neocloud/http"]}`
      Then the API answers 200
      # It asks for the same as the live version.
      When I sync the folder `v2` as release `v2` of `shop`
      Then the source of `shop` has `{"live":"v1","candidate":{"tag":"v2","new_grants":["@neocloud/http"],"held_for":["more_grants"]}}`
      And `GET /apps/shop/` is not served
      And the versions of `shop` are `1 (live)`
      When I promote `v2` of `shop` with `@neocloud/http`
      Then `GET /apps/shop/` answers 200 with "v2"

    Scenario: A pinned app takes only that release
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":"v2"}`
      And I sync the folder `v3` as release `v3` of `shop`
      Then the API refuses it
      And the source of `shop` has `{"pinned":"v2","live":"v1","candidate":null}`
      When I sync the folder `v2` as release `v2` of `shop`
      Then `GET /apps/shop/` answers 200 with "v2"
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      And I sync the folder `v3` as release `v3` of `shop`
      Then `GET /apps/shop/` answers 200 with "v3"

    Scenario: Another source has to be trusted anew
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/other","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      Then `GET /apps/shop/` answers 200 with "v1"
      When I sync the folder `v2` as release `v2` of `shop`
      Then the API refuses it
      # The tag means something else there.
      When I sync the folder `v3` as release `v1` of `shop` from `flying-dice/other`
      Then the source of `shop` has `{"repository":"flying-dice/other","live":null,"candidate":{"tag":"v1","held_for":["new_source"]}}`
      And `GET /apps/shop/` answers 200 with "v1"
      When I promote `v1` of `shop` with `@neocloud/http`
      Then `GET /apps/shop/` answers 200 with "v3"

    Scenario: A rollback stays until the operator resumes the updates
      When I sync the folder `v2` as release `v2` of `shop`
      And I go back to version 1 of `shop`
      And I sync the folder `v2` as release `v2` of `shop`
      Then `GET /apps/shop/` answers 200 with "v1"
      And the source of `shop` has `{"paused":true,"live":"v1","candidate":null}`
      When the server starts again
      And I sync the folder `v3` as release `v3` of `shop`
      Then the source of `shop` has `{"paused":true,"live":"v1","candidate":{"tag":"v3","held_for":["rolled_back"]}}`
      And `GET /apps/shop/` answers 200 with "v1"
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":null,"resume":true}`
      And I sync the folder `v3` as release `v3` of `shop`
      Then `GET /apps/shop/` answers 200 with "v3"
      And the source of `shop` has `{"paused":false,"live":"v3","candidate":null}`
      And the versions of `shop` are `3 (live), 2, 1`

    Scenario: A rollback finds its release again after the source was another one
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/other","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      And I sync the folder `v3` as release `v1` of `shop` from `flying-dice/other`
      And I promote `v1` of `shop` with `@neocloud/http`
      Then `GET /apps/shop/` answers 200 with "v3"
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      And I go back to version 1 of `shop`
      Then the source of `shop` has `{"paused":true,"live":"v1","candidate":null}`
      When the server starts again
      And I sync the folder `v1` as release `v1` of `shop`
      Then the API answers 200
      And the source of `shop` has `{"paused":true,"live":"v1","candidate":null,"problem":null}`
      And `GET /apps/shop/` answers 200 with "v1"
      And the versions of `shop` are `2, 1 (live)`

    Scenario: A rollback to a release whose tag has another content now is refused
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/other","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      And I sync the folder `v3` as release `v1` of `shop` from `flying-dice/other`
      And I promote `v1` of `shop` with `@neocloud/http`
      Then `GET /apps/shop/` answers 200 with "v3"
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      # Version 1 is release `v1` of this source too, with the content of the folder `v1`.
      And I sync the folder `v2` as release `v1` of `shop`
      Then the API answers 200
      When I go back to version 1 of `shop`
      Then the API answers 409 with `{"error":"the release came before with another content: nothing has changed"}`
      When the server starts again
      Then `GET /apps/shop/` answers 200 with "v3"
      And the versions of `shop` are `2 (live), 1`
      And the source of `shop` has `{"paused":false,"live":null,"candidate":{"tag":"v1","held_for":["new_source"]},"problem":null}`

    Scenario: A refused rollback does not start the older version, which could change data
      Given a file `counter/neocloud.json` containing:
        """
        { "apis": ["@neocloud/http", "@neocloud/kv"] }
        """
      And a file `counter/main.luau` containing:
        """
        local kv = require("@neocloud/kv")
        kv.put("starts", (kv.get("starts") or 0) + 1)
        require("@neocloud/http").on_request(function()
          return `counted: {(kv.get("starts") or 0) > 0}`
        end)
        """
      And a file `reader/neocloud.json` containing:
        """
        { "apis": ["@neocloud/http", "@neocloud/kv"] }
        """
      # From here on, only another start of the counter changes the number.
      And a file `reader/main.luau` containing:
        """
        local kv = require("@neocloud/kv")
        kv.delete("starts")
        require("@neocloud/http").on_request(function()
          return `{kv.get("starts") or 0} starts`
        end)
        """
      When I sync the folder `counter` as release `v2` of `shop`
      And I promote `v2` of `shop` with `@neocloud/http, @neocloud/kv`
      Then `GET /apps/shop/` answers 200 with "counted: true"
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/other","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      And I sync the folder `reader` as release `v1` of `shop` from `flying-dice/other`
      And I promote `v1` of `shop` with `@neocloud/http, @neocloud/kv`
      Then `GET /apps/shop/` answers 200 with "0 starts"
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      # Version 2 has the content of the folder `counter` under this tag.
      And I sync the folder `v3` as release `v2` of `shop`
      Then the API answers 200
      When I go back to version 2 of `shop`
      Then the API answers 409 with `{"error":"the release came before with another content: nothing has changed"}`
      And `GET /apps/shop/` answers 200 with "0 starts"
      And the versions of `shop` are `3 (live), 2, 1`

    Scenario: Going back to the source of the live version finds its release, but does not trust new ones
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/other","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      Then the source of `shop` has `{"live":null,"candidate":null}`
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":null}`
      Then the source of `shop` has `{"paused":false,"live":"v1","candidate":null}`
      When the server starts again
      And I sync the folder `v1` as release `v1` of `shop`
      Then the API answers 200
      And the source of `shop` has `{"live":"v1","candidate":null,"problem":null}`
      When I sync the folder `v2` as release `v2` of `shop`
      Then the source of `shop` has `{"live":"v1","candidate":{"tag":"v2","held_for":["new_source"]}}`
      And `GET /apps/shop/` answers 200 with "v1"
      And the versions of `shop` are `1 (live)`

    Scenario: A manual deployment pauses automatic updates
      When I deploy the folder `v2` as `shop`
      Then the API answers 201
      When I sync the folder `v3` as release `v3` of `shop`
      Then the source of `shop` has `{"paused":true,"live":null,"candidate":{"tag":"v3","held_for":["rolled_back"]}}`
      And `GET /apps/shop/` answers 200 with "v2"

  Rule: A preview has nothing of the live app

    Scenario: A preview neither reads nor changes the data of the app
      Given a file `data/neocloud.json` containing:
        """
        { "apis": ["@neocloud/http", "@neocloud/kv", "@neocloud/sql"] }
        """
      And a file `data/main.luau` containing:
        """
        local kv = require("@neocloud/kv")
        local sql = require("@neocloud/sql")

        local function try(read)
          local ok, value = pcall(read)
          return if ok and value ~= nil then tostring(value) else "nothing"
        end

        require("@neocloud/http").on_request(function(request)
          local kept = try(function() return kv.get("kept") end)
          local row = try(function() return sql.query("SELECT 'a row' AS found"):get(1):get("found") end)
          pcall(kv.put, "kept", if request.path == "/live" then "live" else "other")
          return `{kept}, {row}`
        end)
        """
      When I sync the folder `data` as release `v2` of `shop`
      And I promote `v2` of `shop` with `@neocloud/http, @neocloud/kv, @neocloud/sql`
      Then `GET /apps/shop/live` answers 200 with "nothing, a row"
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":false,"pinned":null}`
      And I sync the folder `data` as release `v3` of `shop`
      And I send `POST /api/apps/shop/preview` with the token and the body `{"path":"/"}`
      Then the preview of `shop` has `{"tag":"v3","outcome":"answered","status":200,"body":"nothing, nothing"}`
      And `GET /apps/shop/live` answers 200 with "live, a row"
      And the source of `shop` has `{"live":"v2","candidate":{"tag":"v3"}}`
      And the versions of `shop` are `1 (live)`

    Scenario: A preview gets no settings or secrets, even if the release asks for them
      Given a file `env/neocloud.json` containing:
        """
        { "apis": ["@neocloud/http", "@neocloud/env"], "vars": { "MODE": "default" } }
        """
      And a file `env/main.luau` containing:
        """
        local env = require("@neocloud/env")
        require("@neocloud/http").on_request(function()
          return `{env.get("MODE")} {env.get("API_KEY")}`
        end)
        """
      When I sync the folder `env` as release `v2` of `shop`
      And I promote `v2` of `shop` with `@neocloud/http, @neocloud/env`
      And I change the access of `shop` with `{"settings":{"MODE":"shop-mode"},"secrets":{"API_KEY":"shop-key"}}`
      Then the API answers 200
      When I send `POST /api/apps/shop/source` with the token and the body `{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":false,"pinned":null}`
      And I sync the folder `env` as release `v3` of `shop`
      And I send `POST /api/apps/shop/preview` with the token and the body `{"path":"/"}`
      Then the preview of `shop` has `{"tag":"v3","outcome":"answered","status":200,"body":"default nil"}`
      And `GET /apps/shop/` answers 200 with "shop-mode shop-key"
