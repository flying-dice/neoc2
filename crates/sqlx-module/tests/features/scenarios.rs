use std::{
    env::consts::{DLL_PREFIX, DLL_SUFFIX},
    fs,
    path::{Path, PathBuf},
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
    "/../../requirements/features/025-query-postgresql.feature"
);
const LUAU: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/luau");
const EXAMPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../neoc-module/examples");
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
    /// For `--allow`.
    allowed: &'static str,
    output: Option<Output>,
}

impl World {
    fn new() -> Self {
        let world = Self {
            folder: TempDir::new().unwrap(),
            database: None,
            start: String::new(),
            allowed: "sqlx",
            output: None,
        };
        let luau = ["init.luau", "native.luau"].map(|file| Path::new(LUAU).join(file));
        world.add_package("sqlx", luau, "debug", "sqlx_module");
        world
    }

    /// `luau` has its `init.luau` and its `native.luau`, and `profile` is the folder in [`TARGET`] with the library.
    fn add_package(&self, name: &str, luau: [PathBuf; 2], profile: &str, library: &str) {
        let package = self.folder.path().join(name);
        fs::create_dir(&package).unwrap();
        let [init, native] = luau;
        fs::copy(init, package.join("init.luau")).unwrap();
        fs::copy(native, package.join("native.luau")).unwrap();
        let library = format!("{profile}/{DLL_PREFIX}{library}{DLL_SUFFIX}");
        let to = package.join(format!("native{DLL_SUFFIX}"));
        fs::copy(Path::new(TARGET).join(library), to).unwrap();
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

/// For tasks, which `neoc` itself does not offer.
#[given("the folder `nursery` has the example `nursery` as a package")]
fn has_nursery(world: &mut World) {
    let luau = ["nursery.luau", "nursery-native.luau"].map(|file| Path::new(EXAMPLES).join(file));
    world.add_package("nursery", luau, "debug/examples", "nursery");
    world.allowed = "sqlx,nursery";
}

#[when("I run a script with:")]
fn runs_script(world: &mut World, step: &Step) {
    let script = format!("{}\n{}", world.start, text_of(step));
    fs::write(world.folder.path().join("main.luau"), script).unwrap();
    let database = world.database.as_ref().unwrap();
    let mut neoc = Command::new(Path::new(TARGET).join("debug/neoc"));
    neoc.current_dir(&world.folder)
        .args(["--allow", world.allowed, "main.luau"]);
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
        .args(["--package", "neoc-module", "--example", "nursery"])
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
