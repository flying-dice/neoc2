//! HTTP and WebSockets, both to ask others and to answer them.
//!
//! What waits for the network runs on a thread of its own, which all scripts share. So a script that is busy does not keep
//! the others waiting, and neither does it lose a connection. Its own thread gets events, one after the other, from an
//! async function that it calls again and again.

pub mod client;
pub mod server;
pub mod socket;
#[cfg(test)]
mod tests;
mod tls;

use std::{io, sync::OnceLock};

use tokio::runtime::{Builder, Runtime};

use crate::error::Error;

fn runtime() -> Result<&'static Runtime, Error> {
    // With the error in it, so that no two threads each make one. A runtime cannot be dropped while another one runs tasks.
    static RUNTIME: OnceLock<io::Result<Runtime>> = OnceLock::new();

    let runtime = RUNTIME.get_or_init(|| {
        Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("network")
            .enable_all()
            .build()
    });
    runtime.as_ref().map_err(|error| {
        failed("starting the network")(io::Error::new(error.kind(), error.to_string()))
    })
}

fn failed<E>(action: &'static str) -> impl FnOnce(E) -> Error
where
    E: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    move |error| Error::Network {
        action,
        error: io::Error::other(error),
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
