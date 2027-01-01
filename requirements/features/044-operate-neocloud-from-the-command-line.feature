@neocloud @postgresql
Feature: Operate NeoCloud from the command line
  As an operator or a pipeline
  I want to deploy, configure and roll back apps with `neocloud`
  So that I need no HTTP client, and no secret comes into a command line or a log

  | Command                                                                                | What it does                                                         |
  | -------------------------------------------------------------------------------------- | -------------------------------------------------------------------- |
  | `list`, `status NAME`, `history NAME`, `logs NAME [--limit N]`, `access NAME`          | Only read.                                                           |
  | `deploy NAME FOLDER_OR_TGZ`                                                            | Deploys a folder or a `.tar.gz`, with the files in `public/`.        |
  | `setting NAME KEY`, `secret NAME KEY`                                                  | Set or replace a value, which is exactly the UTF-8 on stdin.         |
  | `unset NAME KEY`                                                                       | Removes a setting or a secret.                                       |
  | `rollback NAME VERSION`                                                                | Goes back to a version.                                              |
  | `remove NAME --yes`                                                                    | Removes the app. Without `--yes`, it does nothing and fails.         |
  | `source NAME [OWNER/REPO ASSET [--pin TAG] [--automatic] [--resume]]`                  | Shows the source of releases, or sets all of it.                     |
  | `sync NAME [OWNER/REPO ASSET TAG FILE]`                                                | Lets the server fetch a release, or sends it one.                    |
  | `promote NAME`                                                                         | Makes a release live, with the approval for the API as JSON on stdin. |

  The server is `NEOCLOUD_URL`, or `--server URL` before the command, which wins. It has to be HTTPS, or HTTP on this computer, without credentials, a query, a fragment or a path.
  The token only comes from `NEOCLOUD_API_TOKEN`.

  A command that succeeds prints the answer of the API as one line of JSON, and `remove` prints `{"removed":true}`. Every other one exits with 1, prints nothing on stdout and says why on
  stderr, without the token, the input or a text of the server. That includes a sync with a `problem` and a change of the access that stops the app, although the API answers 200.

  In these steps, `ADDRESS` is the address of the server, and `PORT` its port.

  Rule: An operator takes an app through its life

    Background:
      Given a file `one/neocloud.json` containing:
        """
        { "apis": ["@neocloud/http", "@neocloud/env"] }
        """
      And a file `one/main.luau` containing:
        """
        local env = require("@neocloud/env")

        local function show(name)
          local value = env.get(name)
          if value == nil then
            return "nothing"
          end
          value = string.gsub(value, string.char(13), "[CR]")
          value = string.gsub(value, string.char(10), "[LF]")
          return value
        end

        if env.get("MODE") == "break-5521" then
          error("private-5521 break-5521")
        end
        require("@neocloud/http").on_request(function()
          return `one: {show("MODE")}, {show("API_KEY")}`
        end)
        """
      And a file `one/public/index.html` containing:
        """
        the page of one
        """
      And a file `one/public/old.txt` containing:
        """
        only in one
        """
      And a file `two/neocloud.json` containing:
        """
        { "apis": ["@neocloud/http", "@neocloud/env"] }
        """
      And a file `two/main.luau` containing:
        """
        require("@neocloud/http").on_request(function() return "two" end)
        """
      And a file `two/public/index.html` containing:
        """
        the page of two
        """
      And a file `two/public/assets/new.txt` containing:
        """
        only in two
        """
      And a server with a database
      When an operator runs `neocloud deploy shop one`
      Then it prints `{"name":"shop","path":"/apps/shop/","state":"running","version":1}`

    Scenario: An app is deployed, changed, rolled back and removed
      Then `GET /apps/shop/` answers with the file `one/public/index.html`
      And `GET /apps/shop/old.txt` answers with the file `one/public/old.txt`
      And `GET /apps/shop/app` answers 200 with "one: nothing, nothing"
      When I pack the folder `two` as `two.tar.gz`
      And an operator runs `neocloud deploy shop two.tar.gz`
      Then it prints `{"name":"shop","path":"/apps/shop/","state":"running","version":2}`
      And `GET /apps/shop/` answers with the file `two/public/index.html`
      And `GET /apps/shop/assets/new.txt` answers with the file `two/public/assets/new.txt`
      And `GET /apps/shop/old.txt` answers 200 with "two"
      When an operator runs `neocloud rollback shop 1`
      Then it prints `{"name":"shop","path":"/apps/shop/","state":"running","version":1}`
      And `GET /apps/shop/` answers with the file `one/public/index.html`
      And `GET /apps/shop/old.txt` answers with the file `one/public/old.txt`
      And `GET /apps/shop/assets/new.txt` answers 200 with "one: nothing, nothing"
      And the versions of `shop` are `2, 1 (live)`
      When an operator runs `neocloud remove shop`
      Then it fails, and says so only on stderr
      And `GET /apps/shop/` answers with the file `one/public/index.html`
      When an operator runs `neocloud remove shop --yes`
      Then it prints `{"removed":true}`
      And `GET /apps/shop/` answers 404 with "there is no app `shop`"
      When an operator runs `neocloud remove shop --yes`
      Then it fails, and says so only on stderr

    Scenario Outline: A command that reads prints what the API answers
      When an operator runs `neocloud deploy shop two`
      Then it prints `{"name":"shop","path":"/apps/shop/","state":"running","version":2}`
      When an operator runs `neocloud <arguments>`
      Then it prints what `GET <path>` answers
      When an operator runs `neocloud <arguments>`
      Then it prints what `GET <path>` answers
      And the versions of `shop` are `2 (live), 1`

      Examples:
        | arguments           | path                        |
        | list                | /api/apps                   |
        | status shop         | /api/apps/shop              |
        | history shop        | /api/apps/shop/deployments  |
        | logs shop           | /api/apps/shop/logs         |
        | logs shop --limit 1 | /api/apps/shop/logs?limit=1 |
        | access shop         | /api/apps/shop/access       |

    Scenario: Settings and secrets come from stdin as they are, and stay out of the output
      When an operator runs `neocloud setting shop MODE` with the input "  mode-5521 ä\n"
      Then it prints what `GET /api/apps/shop/access` answers
      And neither stdout nor stderr has "mode-5521"
      And `GET /apps/shop/app` answers 200 with "one:   mode-5521 ä[LF], nothing"
      When an operator runs `neocloud secret shop API_KEY` with the input "first-5521"
      Then it prints what `GET /api/apps/shop/access` answers
      And neither stdout nor stderr has "first-5521"
      And the access of `shop` names `"API_KEY":"secret"`
      And `GET /apps/shop/app` answers 200 with "one:   mode-5521 ä[LF], first-5521"
      # The next value replaces it.
      When an operator runs `neocloud secret shop API_KEY` with the input "second-5521\r\n\n"
      Then it prints what `GET /api/apps/shop/access` answers
      And neither stdout nor stderr has "second-5521"
      And `GET /apps/shop/app` answers 200 with "one:   mode-5521 ä[LF], second-5521[CR][LF][LF]"
      And the server tells nobody "-5521" of `shop`
      And the database does not have "second-5521"
      When an operator runs `neocloud unset shop MODE`
      Then it prints what `GET /api/apps/shop/access` answers
      And `GET /apps/shop/app` answers 200 with "one: nothing, second-5521[CR][LF][LF]"
      When an operator runs `neocloud unset shop API_KEY`
      Then it prints what `GET /api/apps/shop/access` answers
      And the access of `shop` does not name `API_KEY`
      And `GET /apps/shop/app` answers 200 with "one: nothing, nothing"

    Scenario Outline: A setting can be a word that the answer has for another reason
      When an operator runs `neocloud setting shop MODE` with the input "<value>"
      Then it prints what `GET /api/apps/shop/access` answers
      And the access of `shop` names `"MODE":"plain"`
      And `GET /apps/shop/app` answers 200 with "one: <value>, nothing"

      Examples:
        | value   |
        | http    |
        | running |
        | shop    |
        | plain   |

    Scenario: A value that is refused changes nothing, and is not shown
      When an operator runs `neocloud secret shop API_KEY` with the input "first-5521"
      Then it prints what `GET /api/apps/shop/access` answers
      # A secret does not become a plain setting.
      When an operator runs `neocloud setting shop API_KEY` with the input "plain-5521"
      Then it fails, and says so only on stderr
      And neither stdout nor stderr has "plain-5521"
      When an operator runs `neocloud secret shop API_KEY` with an input that is no UTF-8
      Then it fails, and says so only on stderr
      And neither stdout nor stderr has "pears"
      And `GET /apps/shop/app` answers 200 with "one: nothing, first-5521"

    Scenario: A setting that stops the app is a failure, until another one starts it again
      When an operator runs `neocloud setting shop MODE` with the input "break-5521"
      Then it fails, and says so only on stderr
      And neither stdout nor stderr has "-5521"
      # The API has kept the change.
      And the access of `shop` names `"state":"failed"`
      And `GET /apps/shop/app` is not served
      When an operator runs `neocloud setting shop MODE` with the input "works"
      Then it prints what `GET /api/apps/shop/access` answers
      And `GET /apps/shop/app` answers 200 with "one: works, nothing"

    Scenario: A release that does not start leaves the live one, and its text stays private
      Given a file `broken/neocloud.json` containing:
        """
        { "apis": ["@neocloud/http"] }
        """
      And a file `broken/main.luau` containing:
        """
        error("private-5521")
        """
      When an operator runs `neocloud deploy shop broken`
      Then it fails, and says so only on stderr
      And neither stdout nor stderr has "private-5521"
      And `GET /apps/shop/app` answers 200 with "one: nothing, nothing"
      And the versions of `shop` are `1 (live)`

    Scenario: A rollback to an unknown version says so
      When an operator runs `neocloud rollback shop 99`
      Then it fails, and says so only on stderr
      And the operator is told "unknown version"
      And the versions of `shop` are `1 (live)`

    Scenario Outline: What is not there is a failure that changes nothing
      When an operator runs `neocloud <arguments>`
      Then it fails, and says so only on stderr
      And `GET /apps/shop/app` answers 200 with "one: nothing, nothing"
      And the versions of `shop` are `1 (live)`

      Examples:
        | arguments                    |
        | rollback shop first          |
        | rollback other 1             |
        | status other                 |
        | history other                |
        | logs other                   |
        | access other                 |
        | unset other MODE             |
        | source shop                  |
        | remove other --yes           |
        | remove other/../shop --yes   |
        | deploy shop no-such-folder   |

    Scenario Outline: Nobody operates the server without its token
      When an operator runs `neocloud <arguments>` with the token `guessed-5521`
      Then it fails, and says so only on stderr
      And the operator is told "the server refuses access"
      And neither stdout nor stderr has "guessed-5521"
      When an operator runs `neocloud <arguments>` without a token
      Then it fails, and says so only on stderr
      And `GET /apps/shop/app` answers 200 with "one: nothing, nothing"
      And the versions of `shop` are `1 (live)`

      Examples:
        | arguments           |
        | list                |
        | status shop         |
        | deploy shop two     |
        | access shop         |
        | secret shop API_KEY |
        | rollback shop 1     |
        | remove shop --yes   |

  Rule: A pipeline sends releases, and an operator approves them

    Background:
      Given a release `v1` that asks for `@neocloud/http`
      And a release `v2` that asks for `@neocloud/http`
      And a release `v3` that asks for `@neocloud/http`
      And a file `v1/public/index.html` containing:
        """
        the page of release 1
        """
      And a file `v2/public/index.html` containing:
        """
        the page of release 2
        """
      And I pack the folder `v1` as `v1.tar.gz`
      And I pack the folder `v2` as `v2.tar.gz`
      And I pack the folder `v3` as `v3.tar.gz`
      And a server with a database
      When an operator runs `neocloud source shop flying-dice/shop shop.tar.gz --automatic`
      Then it prints what `GET /api/apps/shop/source` answers
      When an operator runs `neocloud sync shop flying-dice/shop shop.tar.gz v1 v1.tar.gz`
      Then it prints what `GET /api/apps/shop/source` answers
      And the source of `shop` has `{"automatic":true,"pinned":null,"live":null,"candidate":{"tag":"v1"}}`
      And `GET /apps/shop/` answers 404 with "there is no app `shop`"

    Scenario: A release is approved, updated, rolled back and resumed
      When an operator approves `v1` of `shop` with `@neocloud/http`
      Then it prints what `GET /api/apps/shop/source` answers
      And the source of `shop` has `{"live":"v1","candidate":null}`
      And `GET /apps/shop/` answers with the file `v1/public/index.html`
      When an operator runs `neocloud sync shop flying-dice/shop shop.tar.gz v2 v2.tar.gz`
      Then it prints what `GET /api/apps/shop/source` answers
      And `GET /apps/shop/` answers with the file `v2/public/index.html`
      And `GET /apps/shop/app` answers 200 with "v2"
      When an operator runs `neocloud rollback shop 1`
      Then it prints `{"name":"shop","path":"/apps/shop/","state":"running","version":1}`
      And `GET /apps/shop/` answers with the file `v1/public/index.html`
      And `GET /apps/shop/app` answers 200 with "v1"
      When an operator runs `neocloud source shop`
      Then it prints what `GET /api/apps/shop/source` answers
      And the source of `shop` has `{"paused":true,"live":"v1"}`
      When an operator runs `neocloud source shop flying-dice/shop shop.tar.gz --automatic --resume`
      Then it prints what `GET /api/apps/shop/source` answers
      And the source of `shop` has `{"paused":false,"live":"v1"}`
      When an operator runs `neocloud sync shop flying-dice/shop shop.tar.gz v3 v3.tar.gz`
      Then it prints what `GET /api/apps/shop/source` answers
      And `GET /apps/shop/app` answers 200 with "v3"
      And the versions of `shop` are `3 (live), 2, 1`

    Scenario: An approval is only for the release that waits
      When an operator approves `v2` of `shop` with `@neocloud/http`
      Then it fails, and says so only on stderr
      When an operator approves `v1` of `shop` with `@neocloud/http, @neocloud/kv`
      Then it fails, and says so only on stderr
      When an operator runs `neocloud promote shop` with the input "no approval-5521"
      Then it fails, and says so only on stderr
      And neither stdout nor stderr has "approval-5521"
      And `GET /apps/shop/` answers 404 with "there is no app `shop`"
      And the source of `shop` has `{"live":null,"candidate":{"tag":"v1"}}`

    Scenario: A pinned app takes only that release
      When an operator approves `v1` of `shop` with `@neocloud/http`
      Then it prints what `GET /api/apps/shop/source` answers
      # A `+` has to reach the server as it is.
      When an operator runs `neocloud source shop flying-dice/shop shop.tar.gz --pin v2+1 --automatic`
      Then it prints what `GET /api/apps/shop/source` answers
      When an operator runs `neocloud sync shop flying-dice/shop shop.tar.gz v3 v3.tar.gz`
      Then it fails, and says so only on stderr
      And `GET /apps/shop/app` answers 200 with "v1"
      When an operator runs `neocloud sync shop flying-dice/shop shop.tar.gz v2+1 v2.tar.gz`
      Then it prints what `GET /api/apps/shop/source` answers
      And the source of `shop` has `{"pinned":"v2+1","live":"v2+1","candidate":null}`
      And `GET /apps/shop/app` answers 200 with "v2"

    Scenario: A release that arrives but does not start fails the pipeline
      Given a file `v2/main.luau` containing:
        """
        error("private-5521")
        """
      And I pack the folder `v2` as `broken.tar.gz`
      When an operator approves `v1` of `shop` with `@neocloud/http`
      Then it prints what `GET /api/apps/shop/source` answers
      When an operator runs `neocloud sync shop flying-dice/shop shop.tar.gz v2 broken.tar.gz`
      Then it fails, and says so only on stderr
      And neither stdout nor stderr has "private-5521"
      And the source of `shop` has `{"live":"v1","problem":"did_not_start"}`
      And `GET /apps/shop/app` answers 200 with "v1"

  Rule: The token goes only to the server that the operator has named

    Scenario: The flag wins over the variable
      Given another server that answers 200 with `{"apps":[]}`
      When an operator runs `neocloud --server http://ADDRESS/ list` with `NEOCLOUD_URL` as `http://127.0.0.1:1`
      Then it prints `{"apps":[]}`
      And that server got only `GET /api/apps`, with the token

    Scenario: A sync without an archive only asks the server to fetch
      Given another server that answers 200 with `{"repository":"flying-dice/shop","asset":"shop.tar.gz","pinned":null,"automatic":true,"paused":false,"live":"v1","candidate":null,"problem":null}`
      When an operator runs `neocloud sync shop`
      Then it prints `{"repository":"flying-dice/shop","asset":"shop.tar.gz","pinned":null,"automatic":true,"paused":false,"live":"v1","candidate":null,"problem":null}`
      And that server got only `POST /api/apps/shop/sync`, with the token

    Scenario Outline: An address that is not safe or not clear gets no request
      Given another server that answers 200 with `{"apps":[]}`
      When an operator runs `neocloud --server <url> list`
      Then it fails, and says so only on stderr
      And neither stdout nor stderr has "pass-5521"
      When an operator runs `neocloud list` with `NEOCLOUD_URL` as `<url>`
      Then it fails, and says so only on stderr
      And neither stdout nor stderr has "pass-5521"
      # `0.0.0.0` also reaches this computer, but is no loopback address.
      And that server got no request

      Examples:
        | url                            |
        | http://user:pass-5521@ADDRESS  |
        | http://ADDRESS/?key=pass-5521  |
        | http://ADDRESS/#pass-5521      |
        | http://ADDRESS/pass-5521       |
        | http://0.0.0.0:PORT            |
        | ftp://ADDRESS                  |
        | ADDRESS                        |

    Scenario: A server that forbids access is told apart from other failures
      Given another server that answers 403 with `{"error":"private-5521"}`
      When an operator runs `neocloud list`
      Then it fails, and says so only on stderr
      And the operator is told "the server refuses access"

    Scenario Outline: No text of a server that refuses is shown
      Given another server that answers <status> with `<body>`
      When an operator runs `neocloud status shop`
      Then it fails, and says so only on stderr
      And neither stdout nor stderr has "private-5521"
      And neither stdout nor stderr has "token-5521"
      # It also does not follow where the answer leads.
      And that server got only `GET /api/apps/shop`, with the token

      Examples:
        | status | body                                 |
        | 200    | private-5521 token-5521              |
        | 307    | {"error":"private-5521 token-5521"}  |
        | 401    | {"error":"private-5521 token-5521"}  |
        | 403    | {"error":"private-5521 token-5521"}  |
        | 404    | {"error":"private-5521 token-5521"}  |
        | 500    | private-5521 token-5521              |

    Scenario Outline: A problem in an answer with 200 is a failure, without its text
      Given another server that answers 200 with `<body>`
      When an operator runs `neocloud <arguments>` with the input "value-5521"
      Then it fails, and says so only on stderr
      And neither stdout nor stderr has "-5521"

      Examples:
        | arguments           | body                                         |
        | sync shop           | {"live":"v1","problem":"private-5521"}       |
        | setting shop MODE   | {"state":"failed","problem":"private-5521"}  |
        | secret shop API_KEY | {"state":"failed","problem":"private-5521"}  |
        | unset shop MODE     | {"state":"stopped","problem":"private-5521"} |

    Scenario Outline: A rollback that the answer does not confirm is a failure, without its text
      Given another server that answers 200 with `<body>`
      When an operator runs `neocloud rollback shop 1`
      Then it fails, and says so only on stderr
      And the operator is told "The change may have been made"
      And neither stdout nor stderr has "5521"
      And that server got only `POST /api/apps/shop/rollback`, with the token

      Examples:
        | body                                                                           |
        | {"error":"private-5521"}                                                       |
        | {"name":"other-5521","path":"/apps/other-5521/","state":"running","version":1} |
        | {"name":"shop","path":"/apps/shop/","state":"running","version":5521}          |
