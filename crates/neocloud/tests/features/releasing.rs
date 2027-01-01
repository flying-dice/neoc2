//! Steps for the versions of an app.

use std::{
    sync::atomic::Ordering::Relaxed,
    thread,
    time::{Duration, Instant},
};

use cucumber::{given, then, when};
use serde_json::{Value, json};

use crate::{
    World,
    client::{Response, request},
    cores,
    deploying::{archive_of, call, connect, with_token},
    neighbours::{Clients, clients},
};

/// What these steps have to remember.
#[derive(Debug, Default)]
pub struct Releasing {
    /// Clients ask all the time, and each change has to happen while they do.
    is_watched: bool,
    /// Of the changes that were sent at the same time.
    answers: Vec<Response>,
    /// The one of an app, when it was last looked at.
    live: Option<u64>,
}

impl World {
    /// Sends a change to the API.
    pub fn change(&mut self, sent: &str, body: &[u8]) {
        let answered = self.releasing.is_watched.then(|| {
            let answered = clients(self).answered.clone();
            (answered.load(Relaxed), answered)
        });
        self.send(sent, &with_token(), body);
        if let Some((before, answered)) = answered {
            assert!(answered.load(Relaxed) > before, "nobody asked during it");
        }
    }
}

fn rollback_of(app: &str, version: u64) -> (String, Vec<u8>) {
    let sent = format!("POST /api/apps/{app}/rollback");
    let body = json!({ "version": version }).to_string();
    (sent, body.into_bytes())
}

#[given(regex = "^I go back to version ([0-9]+) of `(.+)`$")]
#[when(regex = "^I go back to version ([0-9]+) of `(.+)`$")]
fn go_back(world: &mut World, version: u64, app: String) {
    let (sent, body) = rollback_of(&app, version);
    world.change(&sent, &body);
}

#[given(regex = "^I deploy the folder `(.+)` as `(.+)` ([0-9]+) times$")]
fn deploy_often(world: &mut World, folder: String, app: String, times: usize) {
    let archive = archive_of(world, &folder);
    for _ in 0..times {
        world.change(&format!("POST /api/apps/{app}/deployments"), &archive);
        let response = world.last_response.as_ref().unwrap();
        assert_eq!(response.status, 201, "{response:?}");
    }
}

/// Each version that is kept, with whether it is live.
fn versions_of(world: &World, app: &str) -> Vec<(u64, bool)> {
    let sent = format!("GET /api/apps/{app}/deployments");
    let response = call(&world.server().address(), &sent, &with_token(), b"");
    assert_eq!(response.status, 200, "{response:?}");
    let body: Value = serde_json::from_str(&response.body).unwrap();
    let versions = body["deployments"].as_array().unwrap().iter();
    versions
        .map(|version| {
            let [deployed_at, live_at] = ["deployed_at", "live_at"].map(|time| {
                let time = version[time].as_str().unwrap();
                // Such as `2026-12-29T04:47:06Z`.
                let shape = time.replace(|digit: char| digit.is_ascii_digit(), "0");
                assert_eq!(shape, "0000-00-00T00:00:00Z", "{time}");
                time
            });
            assert!(deployed_at <= live_at, "{version}");
            let number = version["version"].as_u64().unwrap();
            (number, version["live"].as_bool().unwrap())
        })
        .collect()
}

fn live_of(versions: &[(u64, bool)]) -> u64 {
    let mut live = versions.iter().filter(|(_, is_live)| *is_live);
    let (Some((number, _)), None) = (live.next(), live.next()) else {
        panic!("not one version is live: {versions:?}");
    };
    *number
}

#[then(regex = "^the versions of `(.+)` are `(.+)`$")]
fn versions_are(world: &mut World, app: String, expected: String) {
    let versions = versions_of(world, &app).into_iter();
    let versions = versions.map(|(number, is_live)| {
        let live = if is_live { " (live)" } else { "" };
        format!("{number}{live}")
    });
    assert_eq!(versions.collect::<Vec<_>>().join(", "), expected);
}

#[given(regex = "^clients ask for `(.+)` all the time$")]
fn ask_all_the_time(world: &mut World, path: String) {
    const LONGEST_WAIT: Duration = Duration::from_secs(5);

    // More than one, so that there is always a request under way.
    let count = cores().max(4);
    let clients = Clients::start(count, &world.server().address(), &path);
    let start = Instant::now();
    while clients.answered.load(Relaxed) < count {
        assert!(start.elapsed() < LONGEST_WAIT, "they get no answers");
        thread::sleep(Duration::from_millis(10));
    }
    world.clients = Some(clients);
    world.releasing.is_watched = true;
}

#[then(regex = "^each answer to those clients was ([0-9]+) with \"(.*)\" or \"(.*)\"$")]
fn each_answer(world: &mut World, status: u16, one: String, other: String) {
    let answers = clients(world).stop();
    let unexpected = answers
        .iter()
        .find(|(got, body)| *got != status || (*body != one && *body != other));
    assert_eq!(unexpected, None);
}

#[when(regex = "^I send `(.+)` with the token and the body `(.*)`$")]
fn send_body(world: &mut World, sent: String, body: String) {
    world.send(&sent, &with_token(), body.as_bytes());
}

#[then(regex = "^the API answers ([0-9]+)$")]
fn api_answers_status(world: &mut World, status: u16) {
    let response = world.last_response.as_ref().unwrap();
    assert_eq!(response.status, status, "{response:?}");
}

#[given(regex = "^version ([0-9]+) of `(.+)` in the database has the script `(.+)`$")]
async fn has_script(world: &mut World, version: i64, app: String, script: String) {
    let mut connection = connect(world).await;
    let update = "UPDATE neocloud.version_files SET content = $3 WHERE app = $1 AND version = $2 AND path = 'main.luau'";
    let updated = sqlx::query(update)
        .bind(app)
        .bind(version)
        .bind(script.into_bytes())
        .execute(&mut connection)
        .await
        .unwrap();
    assert_eq!(updated.rows_affected(), 1);
}

/// The one table that there was, as the server made it then.
const OLDER_TABLE: &str = "
    CREATE SCHEMA IF NOT EXISTS neocloud;
    CREATE TABLE IF NOT EXISTS neocloud.app_files (
        app text NOT NULL,
        path text NOT NULL,
        content bytea NOT NULL,
        PRIMARY KEY (app, path)
    );";

#[given(regex = "^the database is one from before there were versions, with `(.+)` in it$")]
async fn from_before_versions(world: &mut World, app: String) {
    // It must not use the tables while they change.
    world.server = None;
    let mut connection = connect(world).await;
    let change = format!(
        "DROP VIEW neocloud.app_files; {OLDER_TABLE}
        INSERT INTO neocloud.app_files SELECT app, path, content FROM neocloud.version_files;
        DROP TABLE neocloud.feeds, neocloud.version_releases, neocloud.policies,
            neocloud.version_files, neocloud.versions"
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(change))
        .execute(&mut connection)
        .await
        .unwrap();
    let apps: Vec<String> = sqlx::query_scalar("SELECT DISTINCT app FROM neocloud.app_files")
        .fetch_all(&mut connection)
        .await
        .unwrap();
    assert_eq!(apps, [app]);
}

/// The table of such a server beside the versions, as if it had run in between.
#[given(regex = "^an older server has made its table, with (no app|`.+`) in it$")]
async fn older_table(world: &mut World, app: String) {
    let mut connection = connect(world).await;
    let table = format!("DROP VIEW neocloud.app_files; {OLDER_TABLE}");
    sqlx::raw_sql(sqlx::AssertSqlSafe(table))
        .execute(&mut connection)
        .await
        .unwrap();
    if app == "no app" {
        return;
    }
    sqlx::query("INSERT INTO neocloud.app_files VALUES ($1, 'main.luau', 'older')")
        .bind(app.trim_matches('`'))
        .execute(&mut connection)
        .await
        .unwrap();
}

#[then(regex = "^the older server's table still has `(.+)`$")]
async fn older_table_has(world: &mut World, app: String) {
    let mut connection = connect(world).await;
    let apps: Vec<String> = sqlx::query_scalar("SELECT app FROM neocloud.app_files")
        .fetch_all(&mut connection)
        .await
        .unwrap();
    assert_eq!(apps, [app]);
}

#[when(regex = "^I run `(ALTER TABLE .+)` in the database$")]
async fn run_in_database(world: &mut World, statement: String) {
    let mut connection = connect(world).await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(statement))
        .execute(&mut connection)
        .await
        .unwrap();
}

/// What such a server does first, in its own words.
#[then("a server from before there were versions finds no database that it can use")]
async fn older_server_fails(world: &mut World) {
    let mut connection = connect(world).await;
    sqlx::raw_sql(OLDER_TABLE)
        .execute(&mut connection)
        .await
        .unwrap();
    let names = "SELECT DISTINCT app FROM neocloud.app_files ORDER BY app";
    let names = sqlx::raw_sql(names).execute(&mut connection).await;
    assert!(names.is_err(), "it would start without the apps");
}

#[when(
    regex = "^([0-9]+) operators deploy the folder `(.+)` as `(.+)`, and ([0-9]+) go back to version ([0-9]+), all at the same time$"
)]
fn at_the_same_time(
    world: &mut World,
    deploying: usize,
    folder: String,
    app: String,
    going_back: usize,
    version: u64,
) {
    let deployment = (
        format!("POST /api/apps/{app}/deployments"),
        archive_of(world, &folder),
    );
    let rollback = rollback_of(&app, version);
    let changes = std::iter::repeat_n(&deployment, deploying)
        .chain(std::iter::repeat_n(&rollback, going_back));
    let address = world.server().address();
    let answers: Vec<Response> = thread::scope(|scope| {
        let changes: Vec<_> = changes
            .map(|(sent, body)| scope.spawn(|| call(&address, sent, &with_token(), body)))
            .collect();
        let answers = changes.into_iter().map(|change| change.join().unwrap());
        answers.collect()
    });
    world.releasing.answers = answers;
}

/// Those of [`at_the_same_time`]: the deployments got one new version each, and each rollback the one that it named.
#[then(
    regex = "^each of them is answered as if it were alone, and `(.+)` has the versions ([0-9]+) to ([0-9]+)$"
)]
fn each_as_if_alone(world: &mut World, app: String, newest: u64, oldest: u64) {
    let mut deployed = Vec::new();
    for response in &world.releasing.answers {
        let body: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(body["state"], "running", "{response:?}");
        let number = body["version"].as_u64().unwrap();
        match response.status {
            201 => deployed.push(number),
            200 => assert_eq!(number, oldest, "{response:?}"),
            _ => panic!("{response:?}"),
        }
    }
    deployed.sort_unstable();
    assert_eq!(deployed, (oldest + 1..=newest).collect::<Vec<_>>());
    let versions = versions_of(world, &app);
    let numbers = versions.iter().map(|(number, _)| *number);
    assert!(numbers.eq((oldest..=newest).rev()), "{versions:?}");
    world.releasing.live = Some(live_of(&versions));
}

#[then(regex = "^the same version of `(.+)` is live$")]
fn same_is_live(world: &mut World, app: String) {
    let live = live_of(&versions_of(world, &app));
    assert_eq!(Some(live), world.releasing.live);
}

#[then(
    regex = "^`GET (.+)` answers with \"(.*)\" if version ([0-9]+) is live, and else with \"(.*)\"$"
)]
fn answers_as_live(world: &mut World, path: String, one: String, version: u64, other: String) {
    let live = world.releasing.live.expect("nobody has looked");
    let expected = if live == version { one } else { other };
    let response = request(&world.server().address(), "GET", &path, "", b"");
    assert_eq!((response.status, response.body), (200, expected));
}
