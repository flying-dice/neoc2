use std::{fmt, time::Duration};

use app_databases::{AppDatabases, Error};
use cucumber::{World as _, gherkin::Step, given, then, when, writer::Stats as _};
use sqlx::{
    AssertSqlSafe, ConnectOptions, Executor, Row,
    postgres::{PgConnectOptions, PgListener},
};
use tokio::time::timeout;

use crate::server::Server;

const FEATURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../requirements/features/023-keep-an-apps-data-private.feature"
);

#[derive(cucumber::World)]
#[world(init = Self::new)]
struct World {
    /// Ends with the scenario.
    _server: Server,
    administrator: PgConnectOptions,
    databases: AppDatabases,
    /// Of the last statement, connection or opened app: the first text of each row, or the error.
    result: Result<Vec<String>, String>,
    listener: Option<PgListener>,
}

impl World {
    fn new() -> Self {
        let server = Server::start();
        let administrator = server.administrator();
        Self {
            databases: AppDatabases::new(administrator.clone()),
            administrator,
            _server: server,
            result: Ok(Vec::new()),
            listener: None,
        }
    }

    async fn options(&self, app: &str) -> PgConnectOptions {
        self.databases.open(app).await.unwrap()
    }

    async fn run(&mut self, app: &str, statements: &str) {
        self.result = run(&self.options(app).await, statements).await;
    }
}

impl fmt::Debug for World {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the last result: {:?}", self.result)
    }
}

async fn run(options: &PgConnectOptions, statements: &str) -> Result<Vec<String>, String> {
    let mut connection = options.connect().await.map_err(|error| error.to_string())?;
    let rows = connection.fetch_all(AssertSqlSafe(statements.to_owned()));
    let rows = rows.await.map_err(|error| error.to_string())?;
    Ok(rows.iter().map(|row| row.get(0)).collect())
}

fn text_of(step: &Step) -> &str {
    step.docstring.as_deref().unwrap()
}

#[given(expr = "the apps `{word}` and `{word}` have a database")]
async fn have_databases(world: &mut World, one: String, other: String) {
    for app in [one, other] {
        world.options(&app).await;
    }
}

#[given(expr = "the app `{word}` has a database")]
async fn has_database(world: &mut World, app: String) {
    world.options(&app).await;
}

#[given(expr = "`{word}` has run:")]
async fn has_run(world: &mut World, step: &Step, app: String) {
    world.run(&app, text_of(step)).await;
    assert!(world.result.is_ok(), "{world:?}");
}

#[given("the administrator can only create logins and databases")]
async fn no_superuser(world: &mut World) {
    let create = "CREATE ROLE operator LOGIN NOINHERIT CREATEROLE CREATEDB PASSWORD 'operator'";
    run(&world.administrator, create).await.unwrap();
    let administrator = world.administrator.clone();
    world.administrator = administrator.username("operator").password("operator");
    world.databases = AppDatabases::new(world.administrator.clone());
}

#[given(expr = "the database of `{word}` was made, but is open to every login")]
async fn is_public(world: &mut World, app: String) {
    let name = format!("neocloud_app_{app}");
    let administrator = &world.administrator;
    run(administrator, &format!(r#"CREATE ROLE "{name}""#))
        .await
        .unwrap();
    let create = format!(r#"CREATE DATABASE "{name}" OWNER "{name}""#);
    run(administrator, &create).await.unwrap();
}

#[given(expr = "only the login of `{word}` was made")]
async fn half_done(world: &mut World, app: String) {
    let create = format!(r#"CREATE ROLE "neocloud_app_{app}""#);
    run(&world.administrator, &create).await.unwrap();
}

#[given(expr = "`{word}` listens for `{word}`")]
async fn listens(world: &mut World, app: String, channel: String) {
    let pool = sqlx::PgPool::connect_with(world.options(&app).await);
    let mut listener = PgListener::connect_with(&pool.await.unwrap())
        .await
        .unwrap();
    listener.listen(&channel).await.unwrap();
    world.listener = Some(listener);
}

#[when(regex = "^`(\\w+)` runs `(.+)`$")]
async fn runs(world: &mut World, app: String, statement: String) {
    world.run(&app, &statement).await;
}

#[when(expr = "`{word}` connects to the database of `{word}`")]
async fn connects(world: &mut World, app: String, other: String) {
    let database = world.options(&other).await;
    let database = database.get_database().unwrap();
    let options = world.options(&app).await.database(database);
    world.result = run(&options, "SELECT 'connected'").await;
}

#[when(expr = "`{word}` opens {int} connections at once")]
async fn opens_connections(world: &mut World, app: String, count: usize) {
    let options = world.options(&app).await;
    let mut open = Vec::new();
    for _ in 1..count {
        open.push(options.connect().await.unwrap());
    }
    world.result = run(&options, "SELECT 'connected'").await;
}

#[when("the server starts again")]
async fn starts_again(world: &mut World) {
    world.databases = AppDatabases::new(world.administrator.clone());
}

#[when(expr = "the app `{word}` is opened 8 times at once")]
async fn opened_at_once(world: &mut World, app: String) {
    let databases = &world.databases;
    let open = || databases.open(&app);
    let (a, b, c, d, e, f, g, h) = tokio::join!(
        open(),
        open(),
        open(),
        open(),
        open(),
        open(),
        open(),
        open()
    );
    let mut texts = Vec::new();
    for options in [a, b, c, d, e, f, g, h] {
        texts.extend(run(&options.unwrap(), "SELECT 'connected'").await.unwrap());
    }
    world.result = Ok(texts);
}

#[then("each of them can connect")]
fn all_connected(world: &mut World) {
    assert_eq!(world.result, Ok(vec!["connected".to_owned(); 8]));
}

#[then("an app cannot be opened with these names:")]
async fn cannot_be_opened(world: &mut World, step: &Step) {
    for row in &step.table.as_ref().unwrap().rows {
        let error = world.databases.open(&row[0]).await.unwrap_err();
        assert!(matches!(error, Error::Name(_)), "{error}");
    }
}

#[then(expr = "PostgreSQL refuses `{word}` these statements:")]
async fn refuses(world: &mut World, step: &Step, app: String) {
    for row in &step.table.as_ref().unwrap().rows[1..] {
        world.run(&app, &row[0]).await;
        fails(world, row[1].clone());
    }
}

#[then(expr = "it gets {string}")]
fn gets(world: &mut World, text: String) {
    assert_eq!(world.result, Ok(vec![text]));
}

#[then("it gets nothing")]
fn gets_nothing(world: &mut World) {
    assert_eq!(world.result, Ok(Vec::new()));
}

#[then(regex = "^PostgreSQL refuses with \"(.+)\"$")]
fn fails(world: &mut World, error: String) {
    let actual = world.result.as_ref().unwrap_err();
    assert!(actual.contains(&error), "{actual}");
}

#[then(expr = "`{word}` hears nothing")]
async fn hears_nothing(world: &mut World, app: String) {
    // What it sends itself comes after what was sent before.
    world.run(&app, "NOTIFY news, 'my own'").await;
    let listener = world.listener.as_mut().unwrap();
    let heard = timeout(Duration::from_secs(10), listener.recv()).await;
    assert_eq!(heard.unwrap().unwrap().payload(), "my own");
}

pub async fn run_all() {
    let cucumber = World::cucumber().fail_on_skipped();
    let summary = cucumber.run(FEATURES).await;
    assert!(!summary.execution_has_failed(), "the spec is not met");
    assert!(summary.passed_steps() > 0, "no scenario ran");
}
