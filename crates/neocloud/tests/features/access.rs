//! Steps for what operators grant to an app, and for its settings and secrets.

use std::{thread, time::Duration};

use cucumber::{given, then, when};
use serde_json::Value;

use crate::{
    World,
    client::request,
    deploying::{call, connect, with_token},
};

#[given(regex = "^I change the access of `(.+)` with `(.+)`$")]
#[when(regex = "^I change the access of `(.+)` with `(.+)`$")]
fn change_access(world: &mut World, app: String, body: String) {
    world.change(&format!("POST /api/apps/{app}/access"), body.as_bytes());
    let answer = &world.last_response.as_ref().unwrap().body;
    let sent: Value = serde_json::from_str(&body).unwrap();
    let values = ["settings", "secrets"]
        .into_iter()
        .filter_map(|kind| sent.get(kind)?.as_object())
        .flat_map(|values| values.values().filter_map(Value::as_str));
    for value in values {
        assert!(!answer.contains(value), "{answer}");
    }
}

/// What an operator gets, as text, because only the names in it matter here.
fn answer_to_operator(world: &World, path: &str) -> String {
    let address = world.server().address();
    let response = call(&address, &format!("GET {path}"), &with_token(), b"");
    assert_eq!(response.status, 200, "{response:?}");
    response.body
}

#[then(regex = "^the access of `(.+)` (names|does not name) `(.+)`$")]
fn access_names(world: &mut World, app: String, names: String, name: String) {
    let access = answer_to_operator(world, &format!("/api/apps/{app}/access"));
    assert_eq!(access.contains(&name), names == "names", "{access}");
}

#[then(regex = "^that answer (names|does not name) `(.+)`$")]
fn answer_names(world: &mut World, names: String, name: String) {
    let answer = &world.last_response.as_ref().unwrap().body;
    assert_eq!(answer.contains(&name), names == "names", "{answer}");
}

#[then("the API refuses that")]
fn api_refuses(world: &mut World) {
    let response = world.last_response.as_ref().unwrap();
    assert!((400..500).contains(&response.status), "{response:?}");
}

#[then(regex = "^`GET (.+)` is not served$")]
fn is_not_served(world: &mut World, path: String) {
    let response = request(&world.server().address(), "GET", &path, "", b"");
    assert!((500..600).contains(&response.status), "{response:?}");
}

/// Neither in what the API lists nor in what this server has printed since it started.
#[then(regex = "^the server tells nobody \"(.+)\" of `(.+)`$")]
fn tells_nobody(world: &mut World, value: String, app: String) {
    /// For output that is still on its way. Nothing tells that there is none.
    const QUIET: Duration = Duration::from_millis(500);

    for path in [
        "/api/apps".to_owned(),
        format!("/api/apps/{app}/access"),
        format!("/api/apps/{app}/deployments"),
        format!("/api/apps/{app}/logs"),
    ] {
        let answer = answer_to_operator(world, &path);
        assert!(!answer.contains(&value), "{path}: {answer}");
    }
    thread::sleep(QUIET);
    let printed = world.server().printed_at_all();
    assert!(!printed.contains(&value), "{printed}");
}

/// In no table of the server, the files of the versions included.
#[then(regex = "^the database does not have \"(.+)\"$")]
async fn database_has_not(world: &mut World, value: String) {
    let mut connection = connect(world).await;
    let tables = "SELECT tablename::text FROM pg_tables WHERE schemaname = 'neocloud'";
    let tables: Vec<String> = sqlx::query_scalar(tables)
        .fetch_all(&mut connection)
        .await
        .unwrap();
    assert!(tables.iter().any(|table| table == "version_files"));
    // PostgreSQL writes bytes so.
    let hex: String = value.bytes().map(|byte| format!("{byte:02x}")).collect();
    for table in tables {
        let rows = format!("SELECT kept::text FROM neocloud.\"{table}\" AS kept");
        let rows: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(rows))
            .fetch_all(&mut connection)
            .await
            .unwrap();
        let has_value = |row: &String| row.contains(&value) || row.contains(&hex);
        assert!(!rows.iter().any(has_value), "it is in `{table}`");
    }
}
