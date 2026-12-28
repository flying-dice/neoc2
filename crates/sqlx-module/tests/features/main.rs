//! Runs the feature about queries with the real `neoc`, the real library and a real PostgreSQL.

// As for the tests of `app-databases`.
#[cfg(unix)]
mod scenarios;
#[cfg(unix)]
#[path = "../../../app-databases/tests/features/server.rs"]
mod server;

#[cfg(unix)]
#[tokio::main]
async fn main() {
    scenarios::run_all().await;
}

#[cfg(not(unix))]
fn main() {}
