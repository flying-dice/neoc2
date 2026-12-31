//! [`Pool::query`], [`Pool::exec`] and [`Pool::batch`] with a real PostgreSQL. Each test has an app of its own.

use std::sync::{Arc, Mutex, PoisonError, Weak};

use app_databases::AppDatabases;
use neoc_module::ErrorCode;
use serde_json::{Value, json};
use tokio::runtime::Runtime;

use crate::{Error, Pool, Statement, server::Server};

const MIB: usize = 1 << 20;

struct App {
    pool: Pool,
    _server: Arc<Server>,
}

impl App {
    fn new(name: &str) -> Self {
        let server = server();
        let databases = AppDatabases::new(server.administrator());
        let options = Runtime::new().unwrap().block_on(databases.open(name));
        Self {
            pool: Pool::new(options.unwrap(), MIB).unwrap(),
            _server: server,
        }
    }

    fn query(&self, sql: &str, params: &[Value]) -> Value {
        let rows = self.pool.query(sql, params);
        rows.unwrap_or_else(|error| panic!("{sql}: {error}"))
    }

    fn exec(&self, sql: &str, params: &[Value]) -> u64 {
        let changed = self.pool.exec(sql, params);
        changed.unwrap_or_else(|error| panic!("{sql}: {error}"))
    }

    fn batch(&self, statements: Value) -> Result<Value, Error> {
        let statements: Vec<Statement> = serde_json::from_value(statements).unwrap();
        self.pool.batch(&statements)
    }

    /// The value of this expression in SQL.
    fn value(&self, expression: &str, params: &[Value]) -> Value {
        self.query(&format!("SELECT {expression} AS v"), params)[0]["v"].take()
    }
}

/// The same for all tests that run at once. It ends with the last of them, which one in a `static` would not.
fn server() -> Arc<Server> {
    static SERVER: Mutex<Weak<Server>> = Mutex::new(Weak::new());
    let mut shared = SERVER.lock().unwrap_or_else(PoisonError::into_inner);
    shared.upgrade().unwrap_or_else(|| {
        let server = Arc::new(Server::start());
        *shared = Arc::downgrade(&server);
        server
    })
}

#[test]
fn rows_have_names_and_nested_json() {
    let app = App::new("rows");
    let rows = app.query(
        "SELECT n AS id, 'a' || n AS name, n > 1 AS late, NULL::int AS nothing,
            json_build_object('list', json_build_array(n, NULL)) AS doc, jsonb_build_object('n', n) AS docb
        FROM generate_series(1, 2) n ORDER BY n",
        &[],
    );
    let expected = json!([
        { "id": 1, "name": "a1", "late": false, "nothing": null, "doc": { "list": [1, null] }, "docb": { "n": 1 } },
        { "id": 2, "name": "a2", "late": true, "nothing": null, "doc": { "list": [2, null] }, "docb": { "n": 2 } },
    ]);
    assert_eq!(rows, expected);
    assert_eq!(app.query("SELECT 1 WHERE false", &[]), json!([]));
}

#[test]
fn other_types_are_as_postgresql_makes_json_of_them() {
    let app = App::new("types");
    for (expression, expected) in [
        ("0.5::float8", json!(0.5)),
        ("1.5::numeric", json!(1.5)),
        (
            "'2026-06-09 10:30'::timestamp",
            json!("2026-06-09T10:30:00"),
        ),
        ("ARRAY['a', NULL]", json!(["a", null])),
        ("'10.0.0.1'::inet", json!("10.0.0.1")),
        ("pg_sleep(0)", json!(null)),
    ] {
        assert_eq!(app.value(expression, &[]), expected, "{expression}");
    }
    // More than go to PostgreSQL at once.
    let sql = "SELECT n, n::numeric AS same FROM generate_series(1, 1200) n";
    let rows = app.query(sql, &[]);
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 1200);
    assert!(rows.iter().all(|row| row["n"] == row["same"]));
}

#[test]
fn parameters_get_the_types_of_the_sql() {
    let app = App::new("parameters");
    let large = json!(9_007_199_254_740_993_i64);
    for (expression, param, expected) in [
        ("$1::int + 1", json!(1.0), json!(2)),
        ("$1::bigint", large.clone(), large),
        ("$1::float8", json!(0.5), json!(0.5)),
        ("NOT $1::boolean", json!(true), json!(false)),
        ("$1::text", json!("'; it's é"), json!("'; it's é")),
        ("$1::text", json!([1, "a"]), json!("[1,\"a\"]")),
        ("$1::int IS NULL", json!(null), json!(true)),
        ("$1::jsonb IS NULL", json!(null), json!(true)),
        ("$1::jsonb", json!({ "a": [1] }), json!({ "a": [1] })),
        ("$1::json", json!([true]), json!([true])),
        // What an app has made JSON of itself.
        ("$1::jsonb", json!("{\"a\":[1]}"), json!({ "a": [1] })),
        ("host($1::inet)", json!("10.0.0.1"), json!("10.0.0.1")),
        ("$1::date + 1", json!("2026-06-09"), json!("2026-06-10")),
    ] {
        let found = app.value(expression, std::slice::from_ref(&param));
        assert_eq!(found, expected, "{expression} with {param}");
    }
    for (sql, params, code) in [
        ("SELECT $1::int", vec![], "encode"),
        ("SELECT $1::int", vec![json!(1), json!(2)], "encode"),
        ("SELECT $1::int", vec![json!(1.5)], "encode"),
        ("SELECT $1::text", vec![json!(1)], "encode"),
        ("SELECT $1::jsonb", vec![json!("{")], "database"),
    ] {
        let error = app.pool.query(sql, &params).unwrap_err();
        assert_eq!(error.code(), code, "{sql}: {error}");
    }
}

/// `@neocloud/sql` gives a number of a script from 2^53 on as a float, and an integer of a JSON handle as it is.
#[test]
fn a_bigint_takes_no_float_that_may_be_rounded() {
    const SQL: &str = "SELECT $1::bigint AS v";
    let app = App::new("bigint");
    let batch = |param: &Value, rows: bool| {
        app.batch(json!([{ "sql": SQL, "params": [param], "rows": rows }]))
    };
    for size in [
        9_007_199_254_740_992.0,
        9_007_199_254_740_994.0,
        9_223_372_036_854_775_808.0,
        1e300,
    ] {
        for param in [json!(size), json!(-size)] {
            let params = std::slice::from_ref(&param);
            for (way, error) in [
                ("query", app.pool.query(SQL, params).unwrap_err()),
                ("exec", app.pool.exec(SQL, params).unwrap_err()),
                ("batch", batch(&param, false).unwrap_err()),
                ("batch with rows", batch(&param, true).unwrap_err()),
            ] {
                assert_eq!(error.code(), "encode", "{way} {param}: {error}");
                let problem = "a whole number that a script has exactly";
                assert!(error.to_string().contains(problem), "{way}: {error}");
            }
            // Compared there, because JSON of a `float8` has fewer digits.
            let is_same = format!("$1::float8 = '{param}'::float8");
            assert_eq!(app.value(&is_same, params), json!(true), "{param}");
        }
    }
    for (param, expected) in [
        (json!(9_007_199_254_740_991.0), 9_007_199_254_740_991),
        (json!(-9_007_199_254_740_991.0), -9_007_199_254_740_991),
        (json!(9_007_199_254_740_992_i64), 9_007_199_254_740_992),
        (json!(-9_007_199_254_740_992_i64), -9_007_199_254_740_992),
        (json!(9_007_199_254_740_993_i64), 9_007_199_254_740_993),
        (json!(-9_007_199_254_740_993_i64), -9_007_199_254_740_993),
        (json!(i64::MAX), i64::MAX),
        (json!(i64::MIN), i64::MIN),
    ] {
        let params = std::slice::from_ref(&param);
        let rows = json!([{ "v": expected }]);
        assert_eq!(app.query(SQL, params), rows, "{param}");
        assert_eq!(app.exec(SQL, params), 1, "{param}");
        let results = batch(&param, true).unwrap();
        assert_eq!(results, json!([{ "rows": rows }]), "{param}");
    }
    // In JSON, it is still the integer.
    for (param, expected) in [
        (json!(9_007_199_254_740_992.0), "9007199254740992"),
        (json!(-9_007_199_254_740_994.0), "-9007199254740994"),
        (json!(9_223_372_036_854_775_808.0), "9223372036854775808"),
        (json!(0.5), "0.5"),
    ] {
        for expression in ["$1::json::text", "$1::jsonb::text"] {
            let found = app.value(expression, std::slice::from_ref(&param));
            assert_eq!(found, json!(expected), "{expression} with {param}");
        }
    }
}

/// As the app `notes` does it.
#[test]
fn sets_up_an_app() {
    let app = App::new("notes");
    let sample = json!([{ "body": "It's; one", "pinned": true }, { "body": "two" }]);
    let setup = json!([
        { "sql": "SELECT pg_advisory_xact_lock(hashtext(current_schema()))" },
        { "sql": "
            CREATE TABLE IF NOT EXISTS notes (id serial PRIMARY KEY, body text NOT NULL, pinned boolean NOT NULL);
            CREATE TABLE IF NOT EXISTS meta (k text PRIMARY KEY);
            -- a rule; next to the data
            CREATE OR REPLACE FUNCTION is_blank(body text) RETURNS boolean LANGUAGE sql IMMUTABLE AS $$ SELECT btrim(body) = '' $$;
            CREATE OR REPLACE FUNCTION agent_note(n notes) RETURNS json LANGUAGE plpgsql AS $$
            BEGIN
                RETURN json_build_object('text', n.body);
            END;
            $$;" },
        {
            "sql": "INSERT INTO notes (body, pinned) SELECT x->>'body', coalesce((x->>'pinned')::boolean, false)
                FROM jsonb_array_elements($1) x WHERE NOT EXISTS (SELECT 1 FROM meta)",
            "params": [sample],
        },
        { "sql": "INSERT INTO meta VALUES ('seed') ON CONFLICT DO NOTHING" },
    ]);
    let results = app.batch(setup.clone()).unwrap();
    assert_eq!(results.as_array().unwrap().len(), 4);
    assert_eq!(results[2], json!({ "rows_affected": 2 }));
    assert_eq!(results[3], json!({ "rows_affected": 1 }));
    // Each VM does it again.
    let again = app.batch(setup).unwrap();
    assert_eq!(again[2], json!({ "rows_affected": 0 }));
    assert_eq!(again[3], json!({ "rows_affected": 0 }));

    let board = app.batch(json!([
        { "sql": "DELETE FROM notes WHERE is_blank(body)" },
        { "sql": "UPDATE notes SET pinned = $2 WHERE id = $1 RETURNING id", "params": [2, true], "rows": true },
        { "sql": "SELECT json_build_object('notes', json_agg(agent_note(n) ORDER BY id)) AS doc FROM notes n", "rows": true },
    ]));
    let expected = json!([
        { "rows_affected": 0 },
        { "rows": [{ "id": 2 }] },
        { "rows": [{ "doc": { "notes": [{ "text": "It's; one" }, { "text": "two" }] } }] },
    ]);
    assert_eq!(board.unwrap(), expected);
}

#[test]
fn exec_counts_rows() {
    let app = App::new("exec");
    assert_eq!(app.exec("CREATE TABLE t (a int)", &[]), 0);
    let insert = "INSERT INTO t SELECT generate_series(1, $1::int)";
    assert_eq!(app.exec(insert, &[json!(5)]), 5);
    assert_eq!(app.exec("DELETE FROM t WHERE a > $1", &[json!(3)]), 2);
    assert_eq!(app.exec("UPDATE t SET a = 0", &[]), 3);
    // Several without parameters are one transaction.
    let failed = app.pool.exec("DELETE FROM t; SELECT 1 / 0", &[]);
    assert_eq!(failed.unwrap_err().code(), "database");
    assert_eq!(app.value("(SELECT count(*) FROM t)", &[]), json!(3));
}

#[test]
fn a_batch_applies_all_or_nothing() {
    let app = App::new("batch");
    let table = "CREATE TABLE t (a int UNIQUE DEFERRABLE INITIALLY DEFERRED)";
    app.exec(table, &[]);
    let insert = json!({ "sql": "INSERT INTO t VALUES ($1)", "params": [1] });
    for (last, code) in [
        (json!({ "sql": "SELECT 1 / 0" }), "database"),
        (json!({ "sql": "SELECT $1::int", "rows": true }), "encode"),
        // Only the end of the transaction finds this.
        (insert.clone(), "unique_violation"),
        (json!({ "sql": "COMMIT" }), "database"),
        (json!({ "sql": "COMMIT", "rows": true }), "database"),
        (json!({ "sql": "SELECT 1; COMMIT; SELECT 2" }), "database"),
        (json!({ "sql": "DO $$ BEGIN COMMIT; END $$" }), "database"),
    ] {
        let several = json!({ "sql": "CREATE TABLE made (a int); INSERT INTO made VALUES (2)" });
        let error = app.batch(json!([insert, several, last])).unwrap_err();
        assert_eq!(error.code(), code, "{last}: {error}");
        assert_eq!(app.value("(SELECT count(*) FROM t)", &[]), json!(0));
        let is_gone = app.value("to_regclass('made') IS NULL", &[]);
        assert_eq!(is_gone, json!(true), "{last}");
    }
    assert_eq!(app.batch(json!([])).unwrap(), json!([]));
    assert!(app.batch(json!([insert])).is_ok());
    assert_eq!(app.value("(SELECT count(*) FROM t)", &[]), json!(1));
}

#[test]
fn rows_that_are_too_large_leave_nothing_written() {
    let app = App::new("limit");
    app.exec("CREATE TABLE t (a text)", &[]);
    let check = |result: Result<Value, Error>| {
        let error = result.unwrap_err();
        let is_expected = matches!(error, Error::TooLargeAndRolledBack(MIB));
        assert!(is_expected, "{error}");
        assert_eq!(app.value("(SELECT count(*) FROM t)", &[]), json!(0));
    };
    for sql in [
        // Only together.
        "INSERT INTO t SELECT repeat('x', 1000) FROM generate_series(1, 2000) RETURNING a",
        // A message for which there is no room.
        "INSERT INTO t VALUES (repeat('x', 2000000)) RETURNING a",
        // Small as a text, but not once it is parsed.
        "INSERT INTO t VALUES ('') RETURNING (SELECT jsonb_agg('{}'::jsonb) FROM generate_series(1, 10000))",
    ] {
        check(app.pool.query(sql, &[]));
    }
    // The limit is for the whole batch.
    let half =
        json!({ "sql": "INSERT INTO t VALUES (repeat('x', 600000)) RETURNING a", "rows": true });
    check(app.batch(json!([half, half])));
    assert!(app.batch(json!([half])).is_ok());
}

#[test]
fn an_app_has_only_its_own_tables() {
    let app = App::new("one");
    let other = App::new("other");
    app.exec("CREATE TABLE secrets (a int)", &[]);
    let is_there = "to_regclass('secrets') IS NOT NULL";
    assert_eq!(app.value(is_there, &[]), json!(true));
    assert_eq!(other.value(is_there, &[]), json!(false));
}
