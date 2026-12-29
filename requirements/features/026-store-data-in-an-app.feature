@neocloud
Feature: Store data in an app
  As an app developer
  I want my app to have a database on NeoCloud
  So that it keeps its data, and no other app can read it

  With `NEOCLOUD_DATABASE_URL`, the address of a PostgreSQL, each app has [a database of its own](023-keep-an-apps-data-private.feature). Its scripts load `@sqlx`, which has the functions of
  [the module `sqlx`](025-query-postgresql.feature), and `connect` always leads to that database. The address that a script gives counts only for `neoc`, where `@sqlx` is an alias in
  `.luaurc` for the folder of the module. That folder must be outside of the app's, because NeoCloud takes no app with a native module.

  An app can prepare its tables and functions in `main.luau`, with `IF NOT EXISTS` or `OR REPLACE`, since each VM runs that. When the server has a PostgreSQL, they do so one after another.

  All VMs of an app share 10 connections. More queries wait for one, and hold up no other app. A statement may take 10 seconds, and the rows of a query 16 MiB. What a script changes on a connection,
  such as `search_path`, is as before for the next query.

  No message from PostgreSQL may be larger than 16 MiB either, such as a row or an error. NeoCloud makes no room for a larger one. The query fails, and its connection is closed. This is for each
  connection, so an app with 10 connections can have about 160 MiB on the way, besides rows.

  The login in the address must be able to create logins and databases.

  Background:
    Given a file `shop/main.luau` containing:
      """
      local net = require("@lute/net/server")
      local sqlx = require("@sqlx")
      local pool = sqlx.PgPool.connect("postgres://localhost/shop")

      sqlx.raw_sql("CREATE TABLE IF NOT EXISTS orders (customer text)"):execute(pool)
      sqlx.raw_sql("CREATE OR REPLACE VIEW customers AS SELECT customer FROM orders"):execute(pool)

      net.serve(function(request)
        if request.method == "POST" then
          sqlx.query("INSERT INTO orders VALUES ($1)"):bind(request.body):execute(pool)
          return { status = 201, body = "" }
        elseif request.path == "/slow" then
          sqlx.query("SELECT pg_sleep(1)::text"):fetch_all(pool)
        end
        return sqlx.query("SELECT coalesce(string_agg(customer, ' '), 'none') FROM customers"):fetch_one(pool):get(0)
      end)
      """

  Scenario: Data is still there after the server has started again
    Given a PostgreSQL for apps
    When I run `neocloud dev shop`
    Then `GET /apps/shop/` answers 200 with "none"
    And `POST /apps/shop/` with the header `X-Kind: order` and the body "Ada" answers 201 with ""
    And `GET /apps/shop/` answers 200 with "Ada"
    When I run `neocloud dev shop`
    Then `GET /apps/shop/` answers 200 with "Ada"

  Scenario Outline: Another app cannot get there
    Given a PostgreSQL for apps
    And a file `blog/main.luau` containing:
      """
      local sqlx = require("@sqlx")
      local pool = <pool>
      require("@lute/net/server").serve(function()
        local query = sqlx.query("SELECT current_database()::text, to_regclass('orders')::text")
        local row = query:fetch_one(pool)
        return `{row:get(0)} {row:get(1)}`
      end)
      """
    When I run `neocloud dev shop`
    And I run `neocloud dev blog`
    Then `GET /apps/blog/` answers 200 with "neocloud_app_blog nil"

    Examples:
      | pool                                                                        |
      | sqlx.PgPool.connect("postgres://neocloud_app_shop@localhost/neocloud_app_shop") |
      | sqlx.PgPool.connect_lazy("postgres://postgres@localhost/neocloud_app_shop") |

  Scenario: Queries that wait hold up no other request
    Given a PostgreSQL for apps
    When I run `neocloud dev shop`
    Then 10 requests at once to `/apps/shop/slow` are all answered within 5 seconds
    And 200 requests at once to `/apps/shop/` are all answered within 5 seconds

  Scenario Outline: A query has limits
    Given a PostgreSQL for apps
    And a file `limits/main.luau` containing:
      """
      local sqlx = require("@sqlx")
      local pool = sqlx.PgPool.connect("postgres://localhost")
      require("@lute/net/server").serve(function()
        sqlx.raw_sql("SET statement_timeout = 0; SET search_path = nowhere"):execute(pool)
        local ok, result = pcall(function()
          return sqlx.query("<query>"):fetch_one(pool):get(0)
        end)
        return if ok then result else result.message
      end)
      """
    When I run `neocloud dev limits`
    Then `GET /apps/limits/` answers 200 with "<result>"
    And `GET /apps/limits/` answers 200 with "<result>"

    Examples:
      | query                             | result                                                                             |
      | SHOW statement_timeout            | 10s                                                                                |
      | SELECT current_schema()::text     | public                                                                             |
      | SELECT repeat('x', 17000000)      | PostgreSQL sent a message of more than 16 MiB, such as a row with a large value. Select less of it, for example with `substr`. What the query has written may stay |

  Scenario: Rows without columns count too
    Given a PostgreSQL for apps
    And a file `empty/main.luau` containing:
      """
      local sqlx = require("@sqlx")
      local pool = sqlx.PgPool.connect("postgres://localhost")
      require("@lute/net/server").serve(function()
        return select(2, pcall(function()
          return #sqlx.query("SELECT FROM generate_series(1, 1000000)"):fetch_all(pool)
        end)).message
      end)
      """
    When I run `neocloud dev empty`
    Then `GET /apps/empty/` answers 200 with "the rows of this query have more than 16 MiB. Select fewer at a time, with `LIMIT`. What it has written stays"

  @linux
  Scenario: A large value never reaches the server
    Given a PostgreSQL for apps
    And a file `large/main.luau` containing:
      """
      local sqlx = require("@sqlx")
      local pool = sqlx.PgPool.connect("postgres://localhost")
      local failing = {
        ["/value"] = "SELECT repeat('x', 100000000)",
        ["/error"] = "DO $$ BEGIN RAISE EXCEPTION '%', repeat('x', 20000000); END $$",
      }
      require("@lute/net/server").serve(function(request)
        if failing[request.path] then
          return select(2, pcall(function()
            return sqlx.query(failing[request.path]):fetch_all(pool)
          end)).message
        end
        local length = if request.path == "/almost" then 16700000 else 1
        return tostring(#sqlx.query("SELECT repeat('x', $1)"):bind(length):fetch_one(pool):get(0))
      end)
      """
    When I run `neocloud dev large`
    Then `GET /apps/large/` answers 200 with "1"
    When I note the most memory that NeoCloud has had
    Then 11 times `GET /apps/large/value` answers 200 with "PostgreSQL sent a message of more than 16 MiB, such as a row with a large value. Select less of it, for example with `substr`. What the query has written may stay"
    And the most memory that NeoCloud has had grew by less than 30 MiB
    And 11 times `GET /apps/large/error` answers 200 with "PostgreSQL sent a message of more than 16 MiB, such as a row with a large value. Select less of it, for example with `substr`. What the query has written may stay"
    And 11 times `GET /apps/large/` answers 200 with "1"
    And 20 requests at once to `/apps/large/` are all answered within 5 seconds
    And `GET /apps/large/almost` answers 200 with "16700000"

  Scenario: Without a PostgreSQL, an app that wants a database does not start
    When I run `neocloud dev shop`
    Then it fails with "this NeoCloud has no database for apps, because `NEOCLOUD_DATABASE_URL` is not set"

  Scenario: A PostgreSQL that is not there
    Given `NEOCLOUD_DATABASE_URL` is `postgres://127.0.0.1:1`
    When I run `neocloud dev shop`
    Then it fails with "shop: cannot prepare the app's database"
