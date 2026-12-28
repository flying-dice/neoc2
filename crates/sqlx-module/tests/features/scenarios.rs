use std::{
    env::consts::{DLL_PREFIX, DLL_SUFFIX},
    fs,
    path::Path,
    process::{Command, Output},
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

use app_databases::AppDatabases;
use cucumber::{World as _, gherkin::Step, given, then, when, writer::Stats as _};
use sqlx::{AssertSqlSafe, ConnectOptions, Executor, postgres::PgConnectOptions};
use tempfile::TempDir;

use crate::server::Server;

const FEATURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../requirements/features/024-query-postgresql.feature"
);
const LUAU: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/luau");
/// `target`, where cargo puts its `tmp`.
const TARGET: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/..");

/// Of one server for all scenarios, where each has an app of its own.
static DATABASES: OnceLock<AppDatabases> = OnceLock::new();

#[derive(Debug, cucumber::World)]
#[world(init = Self::new)]
struct World {
    folder: TempDir,
    database: Option<PgConnectOptions>,
    /// In front of each script.
    start: String,
    output: Option<Output>,
}

impl World {
    fn new() -> Self {
        let folder = TempDir::new().unwrap();
        let module = folder.path().join("sqlx");
        fs::create_dir(&module).unwrap();
        for file in ["init.luau", "native.luau"] {
            fs::copy(Path::new(LUAU).join(file), module.join(file)).unwrap();
        }
        let library = format!("debug/{DLL_PREFIX}sqlx_module{DLL_SUFFIX}");
        let name = format!("native{DLL_SUFFIX}");
        fs::copy(Path::new(TARGET).join(library), module.join(name)).unwrap();
        Self {
            folder,
            database: None,
            start: String::new(),
            output: None,
        }
    }

    fn stdout(&self) -> String {
        let output = self.output.as_ref().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        String::from_utf8(output.stdout.clone()).unwrap()
    }
}

fn text_of(step: &Step) -> &str {
    step.docstring.as_deref().unwrap().trim_matches('\n')
}

/// As a table of a feature has it.
fn with_escapes(text: &str) -> String {
    text.replace("\\n", "\n")
}

#[given("a database with this table:")]
async fn has_table(world: &mut World, step: &Step) {
    static SCENARIOS: AtomicUsize = AtomicUsize::new(0);

    let app = format!("scenario-{}", SCENARIOS.fetch_add(1, Ordering::Relaxed));
    let options = DATABASES.get().unwrap().open(&app).await.unwrap();
    let mut connection = options.connect().await.unwrap();
    let statements = AssertSqlSafe(text_of(step).to_owned());
    connection.execute(statements).await.unwrap();
    world.database = Some(options);
}

#[given("each script starts with:")]
fn starts_with(world: &mut World, step: &Step) {
    world.start = text_of(step).to_owned();
}

#[given(expr = "a file `{word}` containing:")]
fn has_file(world: &mut World, step: &Step, name: String) {
    fs::write(world.folder.path().join(name), text_of(step)).unwrap();
}

#[when("I run a script with:")]
fn runs_script(world: &mut World, step: &Step) {
    let script = format!("{}\n{}", world.start, text_of(step));
    fs::write(world.folder.path().join("main.luau"), script).unwrap();
    let database = world.database.as_ref().unwrap();
    let mut neoc = Command::new(Path::new(TARGET).join("debug/neoc"));
    neoc.current_dir(&world.folder)
        .args(["--allow", "sqlx", "main.luau"]);
    neoc.env("PGHOST", database.get_socket().unwrap())
        .env("PGPORT", database.get_port().to_string())
        .env("PGUSER", database.get_username())
        .env("PGPASSWORD", database.to_url_lossy().password().unwrap())
        .env("PGDATABASE", database.get_database().unwrap());
    world.output = Some(neoc.output().unwrap());
}

#[then(regex = "^stdout is \"(.*)\"$")]
fn stdout_is(world: &mut World, expected: String) {
    assert_eq!(world.stdout().trim_end(), with_escapes(&expected));
}

#[then(regex = "^stdout contains \"(.*)\"$")]
fn stdout_contains(world: &mut World, expected: String) {
    let stdout = world.stdout();
    assert!(stdout.contains(&expected), "{stdout}");
}

fn build_programs() {
    let status = Command::new(env!("CARGO"))
        .args(["build", "--package", "neoc-cli", "--bin", "neoc"])
        .args(["--package", "sqlx-module", "--lib"])
        .args(["--target-dir", TARGET])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .status()
        .unwrap();
    assert!(status.success(), "the programs did not build");
}

pub async fn run_all() {
    build_programs();
    let server = Server::start();
    let databases = AppDatabases::new(server.administrator());
    assert!(DATABASES.set(databases).is_ok());
    let cucumber = World::cucumber().fail_on_skipped();
    let summary = cucumber.run(FEATURE).await;
    drop(server);
    assert!(!summary.execution_has_failed(), "the spec is not met");
    assert!(summary.passed_steps() > 0, "no scenario ran");
}
