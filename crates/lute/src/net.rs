//! HTTP and WebSockets, both to ask others and to answer them.
//!
//! What waits for the network runs on a thread of its own, which all scripts share. So a script that is busy does not keep
//! the others waiting, and neither does it lose a connection. Its own thread gets events, one after the other, from an
//! async function that it calls again and again.

pub mod client;
pub mod server;
pub mod socket;
mod tls;

use std::sync::OnceLock;

use tokio::runtime::{Builder, Runtime};

use crate::error::Error;

fn runtime() -> Result<&'static Runtime, Error> {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();

    if let Some(runtime) = RUNTIME.get() {
        return Ok(runtime);
    }
    let runtime = Builder::new_multi_thread()
        .worker_threads(1)
        .thread_name("network")
        .enable_all()
        .build();
    let runtime = runtime.map_err(failed("starting the network"))?;
    // Another thread can be first. Nothing runs on ours yet, so it can end without waiting for that.
    Ok(RUNTIME.get_or_init(|| runtime))
}

fn failed<E>(action: &'static str) -> impl FnOnce(E) -> Error
where
    E: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    move |error| Error::Network {
        action,
        error: std::io::Error::other(error),
    }
}

/// The names and values of headers, each name with its value behind it, as scripts pass them.
fn pairs<'a>(texts: &'a [&'a [u8]]) -> impl Iterator<Item = (&'a [u8], &'a [u8])> {
    texts
        .as_chunks()
        .0
        .iter()
        .map(|&[name, value]| (name, value))
}
