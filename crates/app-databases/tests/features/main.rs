//! Runs the feature about the data of apps against a real PostgreSQL.

// The servers that NeoCloud runs on are tested on Linux, as in CI.
#[cfg(unix)]
mod server;

#[cfg(unix)]
#[tokio::main]
async fn main() {
    scenarios::run_all().await;
}

#[cfg(not(unix))]
fn main() {}

#[cfg(unix)]
mod scenarios;
