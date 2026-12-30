@sqlx-module
Feature: Query PostgreSQL from a script
  As an app developer
  I want to use SQL in my scripts as I would in Rust
  So that my app can store its data

  The module `sqlx` has the names of the Rust crate `sqlx`, for the part of it that is listed here. It is a [native module](021-use-a-native-module.feature)
  in a folder with files of Luau, so a script needs the permission `sqlx`.

  Numbers, strings, booleans and buffers go into SQL and come back for these types of PostgreSQL: `bool`, `int2`, `int4`, `int8`, `float4`, `float8`, `bytea`,
  `text` and the others for texts. For any other type, the SQL has a cast: `$1::text::jsonb` to write, and `data::text` to read.

  Still to come: transactions over several calls. Several statements in one `raw_sql` are one transaction, and what a
  call leaves open is undone.

  On NeoCloud, an app gets the same module [with its own database](026-store-data-in-an-app.feature).

  Background:
    Given a database with this table:
      """
      CREATE TABLE users (id int4 PRIMARY KEY, name text NOT NULL, score float8, photo bytea);
      INSERT INTO users VALUES (1, 'Ada', 2.5, '\xff00'), (2, 'Grace', NULL, NULL);
      """
    And each script starts with:
      """
      local sqlx = require("./sqlx")
      local pool = sqlx.PgPool.connect("postgres://")
      """

  Scenario Outline: A script reads and writes
    When I run a script with:
      """
      <script>
      """
    Then stdout is "<result>"

    Examples:
      | script                                                                                                        | result    |
      | print(sqlx.query("SELECT name FROM users WHERE id = $1"):bind(2):fetch_one(pool):get("name"))                 | Grace     |
      | print(#sqlx.query("SELECT * FROM users"):fetch_all(pool))                                                     | 2         |
      | print(sqlx.query("SELECT name FROM users ORDER BY id DESC"):fetch_all(pool)[2]:get(0))                        | Ada       |
      | print(sqlx.query("SELECT score FROM users WHERE id = 1"):fetch_one(pool):get("score"))                        | 2.5       |
      | print(sqlx.query("SELECT score, id FROM users WHERE id = 2"):fetch_one(pool):get("score"))                    | nil       |
      | print(sqlx.query("SELECT score, id FROM users WHERE id = 2"):fetch_one(pool):get("id"))                       | 2         |
      | print(string.byte(sqlx.query("SELECT photo FROM users WHERE id = 1"):fetch_one(pool):get("photo")))           | 255       |
      | print(sqlx.query("SELECT name FROM users WHERE id = 3"):fetch_optional(pool))                                 | nil       |
      | print(sqlx.query("UPDATE users SET score = $1"):bind(nil):execute(pool):rows_affected())                      | 2         |
      | print(sqlx.query("UPDATE users SET photo = $1 WHERE id = 1"):bind(buffer.create(3)):execute(pool):rows_affected()) | 1    |
      | print(sqlx.query("SELECT name FROM users WHERE name = $1"):bind("' OR true --"):fetch_optional(pool))         | nil       |
      | print(sqlx.query("SELECT $1::text::jsonb->>'a' AS a"):bind('{"a": "b"}'):fetch_one(pool):get("a"))            | b         |
      | print(sqlx.query("SELECT count(*) FROM users"):fetch_one(pool):get("count"))                                  | 2         |
      | print(sqlx.query("SELECT $1::float4 = 0.1::float4 AS same"):bind(0.1):fetch_one(pool):get("same"))            | true      |

  Scenario Outline: A mistake is an error in the script
    When I run a script with:
      """
      print(pcall(function() return <call> end))
      """
    Then stdout contains "<error>"

    Examples:
      | call                                                                  | error                                                                              |
      | sqlx.query("SELECT 1 FROM users WHERE id = $1"):bind(1.5):fetch_all(pool) | cannot bind parameter $1: it is INT4 in the SQL, which takes a whole number     |
      | sqlx.query("SELECT 1 FROM users WHERE id = $1"):bind(3e9):fetch_all(pool) | cannot bind parameter $1: it is INT4 in the SQL, which takes a smaller number   |
      | sqlx.query("SELECT 1 FROM users WHERE id = $1"):bind("1"):fetch_all(pool) | cannot bind parameter $1: it is INT4 in the SQL, which takes a number           |
      | sqlx.query("SELECT $1::float4"):bind(16777217):fetch_all(pool)        | cannot bind parameter $1: it is FLOAT4 in the SQL, which takes a number with fewer digits |
      | sqlx.query("SELECT $1::float4"):bind(1e18):fetch_all(pool)            | cannot bind parameter $1: it is FLOAT4 in the SQL, which takes a number with fewer digits |
      | sqlx.query("SELECT $1::float4"):bind(1e39):fetch_all(pool)            | cannot bind parameter $1: it is FLOAT4 in the SQL, which takes a number with fewer digits |
      | sqlx.query("SELECT $1::jsonb"):bind("1"):fetch_all(pool)              | write `$1::text::JSONB`                                                            |
      | sqlx.query("SELECT 1 FROM users WHERE id = $1"):fetch_all(pool)       | the statement has 1 parameters, and 0 were bound                                   |
      | sqlx.query("SELECT now()"):fetch_all(pool)                            | cannot read column "now": it is TIMESTAMPTZ. Select it as `::text`                 |
      | sqlx.query("SELECT 9007199254740993 AS id"):fetch_all(pool)           | cannot read column "id": 9007199254740993 is too large for a number                |
      | sqlx.query("SELECT id FROM users WHERE id = 3"):fetch_one(pool)       | main.luau:3: no rows returned by a query that expected to return at least one row  |
      | sqlx.query("SELECT id FROM users"):fetch_one(pool):get("ID")          | main.luau:3: no column found for name: ID                                          |
      | sqlx.query("SELECT id FROM users"):fetch_one(pool):get(1)             | main.luau:3: column index out of bounds: the len is 1, but the index is 1          |
      | sqlx.query("SELECT 1"):fetch_all({})                                  | main.luau:3: PgPool expected                                                       |
      | sqlx.query("SELEC 1"):fetch_all(pool)                                 | syntax error at or near "SELEC"                                                    |

  Scenario Outline: An error has a code
    When I run a script with:
      """
      print(select(2, pcall(function() return <call> end)).code)
      """
    Then stdout is "<code>"

    Examples:
      | call                                                          | code               |
      | sqlx.raw_sql("INSERT INTO users VALUES (1, 'Ada')"):execute(pool) | unique_violation   |
      | sqlx.raw_sql("INSERT INTO users VALUES (3)"):execute(pool)    | not_null_violation |
      | sqlx.query("SELECT * FROM missing"):fetch_all(pool)           | database           |
      | sqlx.PgPool.connect("localhost")                             | configuration      |

  Scenario: Several statements in one text are one transaction
    When I run a script with:
      """
      pcall(function()
          sqlx.raw_sql("DELETE FROM users; INSERT INTO users VALUES (3)"):execute(pool)
      end)
      print(#sqlx.query("SELECT id FROM users"):fetch_all(pool))
      """
    Then stdout is "2"

  Scenario Outline: A transaction that a call leaves open is undone
    When I run a script with:
      """
      pcall(function()
          sqlx.raw_sql("<statements>"):execute(pool)
      end)
      for _ = 1, 20 do
          assert(#sqlx.query("SELECT id FROM users"):fetch_all(pool) == 2)
      end
      print("2")
      """
    Then stdout is "2"

    Examples:
      | statements                                            |
      | BEGIN; INSERT INTO users VALUES (1, 'again'); COMMIT  |
      | BEGIN; DELETE FROM users                              |

  Scenario Outline: The next query finds nothing of the one before
    When I run a script with:
      """
      sqlx.raw_sql("<statement>"):execute(pool)
      for _ = 1, 20 do
          assert(sqlx.query("SELECT (<question>)::text"):fetch_one(pool):get(0) == "<answer>")
      end
      print("nothing")
      """
    Then stdout is "nothing"

    Examples:
      | statement                          | question                                                      | answer |
      | SET search_path = nowhere          | current_schema()                                              | public |
      | CREATE TEMP TABLE users (id int4)  | SELECT count(*) FROM users                                    | 2      |
      | PREPARE mine AS SELECT 1           | SELECT count(*) FROM pg_prepared_statements                   | 0      |

  Scenario Outline: PostgreSQL refuses a row only at the end
    When I run a script with:
      """
      sqlx.raw_sql("ALTER TABLE users ADD boss int4 REFERENCES users DEFERRABLE INITIALLY DEFERRED"):execute(pool)
      local insert = sqlx.query("INSERT INTO users (id, name, boss) VALUES (3, 'Alan', 4) RETURNING <column>")
      print(select(2, pcall(function() return insert:fetch_one(pool) end)).code)
      """
    Then stdout is "foreign_key_violation"

    Examples:
      | column |
      | id     |
      | now()  |

  Scenario: What a script cannot do takes no connection away
    When I run a script with:
      """
      for _ = 1, 20 do
          assert(not pcall(function()
              sqlx.raw_sql("COPY users FROM STDIN"):execute(pool)
          end))
      end
      print(#sqlx.query("SELECT id FROM users"):fetch_all(pool))
      """
    Then stdout is "2"

  Scenario: A table changes between two queries
    When I run a script with:
      """
      local all = sqlx.query("SELECT * FROM users ORDER BY id")
      all:fetch_all(pool)
      sqlx.raw_sql("ALTER TABLE users DROP name, ADD email text, ADD name text DEFAULT 'new'"):execute(pool)
      print(all:fetch_one(pool):get("name"))
      """
    Then stdout is "new"

  Scenario: A column gets a larger type between two queries
    When I run a script with:
      """
      local function insert(id)
          sqlx.query("INSERT INTO users VALUES ($1, 'new')"):bind(id):execute(pool)
      end
      insert(3)
      sqlx.raw_sql("ALTER TABLE users ALTER id TYPE int8"):execute(pool)
      insert(3e9)
      print(sqlx.query("SELECT max(id) FROM users"):fetch_one(pool):get("max"))
      """
    Then stdout is "3000000000"

  Scenario: A query that waits holds nothing else up
    Given the folder `nursery` has the example `nursery` as a package
    When I run a script with:
      """
      local task = require("./nursery")
      local waits = task.spawn(function()
          sqlx.query("SELECT pg_sleep(1)::text"):fetch_all(pool)
          print("slow")
      end)
      print(sqlx.query("SELECT 'fast' AS text"):fetch_one(pool):get("text"))
      """
    Then stdout is "fast\nslow"

  Scenario: Many queries at once
    Given the folder `nursery` has the example `nursery` as a package
    When I run a script with:
      """
      local task = require("./nursery")
      local sum, script, left = 0, coroutine.running(), 100
      for i = 1, 100 do
          task.spawn(function()
              local row = sqlx.query("SELECT $1::int4 AS i"):bind(i):fetch_one(pool)
              sum += row:get("i")
              left -= 1
              if left == 0 then task.defer(script) end
          end)
      end
      coroutine.yield()
      print(sum)
      """
    Then stdout is "5050"

  Scenario: A pool of `neoc` reads a value of any size
    When I run a script with:
      """
      print(#sqlx.query("SELECT repeat('x', 17000000)"):fetch_one(pool):get(0))
      """
    Then stdout is "17000000"

  Scenario: A module prepares its pool while it loads
    Given a file `store.luau` containing:
      """
      local sqlx = require("./sqlx")
      return sqlx.PgPool.connect_lazy("postgres://")
      """
    When I run a script with:
      """
      print(#sqlx.query("SELECT id FROM users"):fetch_all(require("./store")))
      """
    Then stdout is "2"
