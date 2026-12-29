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
    And stdout contains "NEOCLOUD_LISTEN"
    And stdout contains "NEOCLOUD_DATABASE_URL"
    And stdout contains "NEOCLOUD_API_TOKEN"
    And stdout does not contain "hidden"

    Examples:
      | arguments    |
      | -h           |
      | --help       |
      | dev --help   |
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
