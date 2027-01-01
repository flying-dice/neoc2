//! Lets an MCP assistant inspect the apps of a NeoCloud server, deploy them and roll them back, with the rights of the API token.
//!
//! What goes wrong is told in fixed texts. They have no token, no address and nothing that an app or the server wrote.

mod operation;
mod server;
mod tools;

use neocloud_client::Client;
use rmcp::transport::stdio;
use tokio::runtime::Builder;

/// Serves MCP on standard input and output until the input ends.
///
/// Takes the server from `NEOCLOUD_URL`, and the token from `NEOCLOUD_API_TOKEN`. Has a Tokio runtime of its own, so it
/// must not be called within another one.
pub fn run() -> Result<(), String> {
    let client = Client::from_env(None)?;
    let runtime = Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|_| "the MCP server cannot start its threads")?;
    let outcome = runtime.block_on(server::serve(client, stdio()));
    // A read of standard input or a request can still be under way, and nobody waits for it any more.
    runtime.shutdown_background();
    outcome
}
