@neocloud
Feature: Rely on the neocloud command line
  As someone who runs NeoCloud by hand and in CI
  I want `neocloud` to behave the same every time
  So that my scripts and pipelines can depend on it

  The streams and statuses are those of [neoc](031-rely-on-the-command-line.feature).

  Scenario Outline: neocloud says how to use it, without the values of its settings
    Given `NEOCLOUD_DATABASE_URL` is `postgres://admin:hidden@localhost/shop`
    When I run `neocloud <arguments>` to its end
    Then it exits with status 0
    And stderr is empty
    And stdout contains "usage: neocloud dev [--listen ADDRESS] FOLDER"
    And stdout contains "neocloud init [FOLDER]"
    And stdout contains "NEOCLOUD_LISTEN"
    And stdout contains "NEOCLOUD_DATABASE_URL"
    And stdout contains "NEOCLOUD_API_TOKEN"
    And stdout does not contain "hidden"

    Examples:
      | arguments    |
      | -h           |
      | --help       |
      | dev --help   |
      | init --help  |
      | serve --help |

  Scenario Outline: neocloud says its version
    When I run `neocloud <flag>` to its end
    Then it exits with status 0
    And stderr is empty
    And stdout is "neocloud" and the version

    Examples:
      | flag      |
      | -V        |
      | --version |
      | init -V   |

  Scenario Outline: A wrong command line says what is wrong, and starts nothing
    When I run `neocloud <arguments>` to its end
    Then it exits with status 1
    And stdout is empty
    And stderr starts with "<problem>", and shows the usage

    Examples:
      | arguments        | problem                                |
      |                  | no command is named                    |
      | run              | there is no command `run`              |
      | --listen [::1]:0 | --listen comes behind `dev` or `serve` |
      | dev              | `dev` needs a FOLDER                   |
      | dev a b          | `dev` takes only one FOLDER            |
      | init a b         | `init` takes only one FOLDER           |
      | init --force     | there is no option `--force`           |
      | serve a          | `serve` takes only options             |
      | serve --port 1   | there is no option `--port`            |
      | serve --api-token=secret | there is no option `--api-token=…` |
      | serve --listen=0.0.0.0:80 | write the address as `--listen ADDRESS` |
      | serve --listen   | --listen needs an ADDRESS              |

  Scenario: A server that cannot start says why, without the usage
    When I run `neocloud serve` to its end
    Then it exits with status 1
    And stdout is empty
    And stderr is "NEOCLOUD_DATABASE_URL is not set"

  @linux
  Scenario Outline: A signal ends `neocloud dev`
    Given a file `hello/main.luau` containing:
      """
      require("@lute/net/server").serve(function() return "Hello" end)
      """
    When I run `neocloud dev hello`
    And I send NeoCloud `<signal>`
    Then `<signal>` has ended NeoCloud

    Examples:
      | signal  |
      | SIGINT  |
      | SIGTERM |

  @postgresql
  Scenario Outline: A signal ends `neocloud serve`
    Given a server with a database
    When I send NeoCloud `<signal>`
    Then `<signal>` has ended NeoCloud

    Examples:
      | signal  |
      | SIGINT  |
      | SIGTERM |

  Rule: `neocloud init` writes a first app, and never changes a file that is there

    The app has a `main.luau` and a `neocloud.json`, which names only `@neocloud/http`. Its name is that of the folder. If that is no name for an app, it is made from the
    English letters and digits in it, or is `app` if there are none. Folders that are missing are made, and other files in the folder stay. They can become a part of the app.

    Scenario: A new app answers
      When I run `neocloud init projects/hello` to its end
      Then it exits with status 0
      And stderr is empty
      And stdout contains "created main.luau and neocloud.json for the app hello"
      And stdout contains "Start it with: neocloud dev "
      # These steps set `NEOCLOUD_LISTEN` to port 0, so only `neocloud dev` can say which one it gets.
      And stdout contains "Then open the URL that it prints, which ends with /apps/hello/"
      And stdout does not contain "http://"
      When I run `neocloud dev projects/hello`
      Then NeoCloud says that `hello` is at `/apps/hello/`
      And `GET /apps/hello/` answers 200 with "Hello from NeoCloud"
      And that answer has the header `content-type: text/plain; charset=utf-8`

    Scenario: Without a folder, the app comes into the current one
      Given a file `My_Shop/notes.txt` containing:
        """
        my notes
        """
      When in the folder `My_Shop`, I run `neocloud init`
      Then it exits with status 0
      And stdout contains "Start it with: neocloud dev ."
      And the file `My_Shop/notes.txt` is:
        """
        my notes
        """
      When I run `neocloud dev My_Shop`
      Then NeoCloud says that `my-shop` is at `/apps/my-shop/`
      And `GET /apps/my-shop/` answers 200 with "Hello from NeoCloud"

    Scenario: A second time changes nothing
      When I run `neocloud init hello` to its end
      Then it exits with status 0
      Given a file `hello/main.luau` containing:
        """
        require("@neocloud/http").on_request(function() return "my edit" end)
        """
      When I run `neocloud init hello` to its end
      Then it exits with status 1
      And stdout is empty
      And stderr is "hello: already there: main.luau, neocloud.json. Nothing was written. Name another FOLDER, or move this away first"
      When I run `neocloud dev hello`
      Then `GET /apps/hello/` answers 200 with "my edit"

    Scenario Outline: One file that is there keeps the other from being written
      Given a file `hello/<mine>` containing:
        """
        mine
        """
      When I run `neocloud init hello` to its end
      Then it exits with status 1
      And stderr is "hello: already there: <mine>. Nothing was written. Name another FOLDER, or move this away first"
      And the file `hello/<mine>` is:
        """
        mine
        """
      And there is no `hello/<other>`

      Examples:
        | mine          | other         |
        | main.luau     | neocloud.json |
        | neocloud.json | main.luau     |

    @linux
    Scenario: A link is not followed, also if it leads nowhere
      Given a link `hello/neocloud.json` to `elsewhere.json`
      When I run `neocloud init hello` to its end
      Then it exits with status 1
      And stderr is "hello: already there: neocloud.json. Nothing was written. Name another FOLDER, or move this away first"
      And there is no `elsewhere.json`
      And there is no `hello/main.luau`
