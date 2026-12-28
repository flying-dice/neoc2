//! HTTP and WebSockets, both to ask others and to answer them.
//!
//! What waits for the network runs on a thread of its own, which all scripts share. So a script that is busy does not keep the others
//! waiting. Its own thread gets what happens, one after the other, from an async function that it calls again and again.

mod address;
pub mod client;
mod frames;
mod http;
mod query;
pub mod server;
#[cfg(test)]
mod tests;
mod tls;
mod transport;
pub mod websocket;

use std::{collections::TryReserveError, io, sync::LazyLock};

use tokio::runtime::{Builder, Runtime};

use crate::error::Error;

/// Adds what has come. How much that is, others say, so there may be no memory for it.
fn add(all: &mut Vec<u8>, more: &[u8]) -> Result<(), TryReserveError> {
    all.try_reserve(more.len())?;
    all.extend(more);
    Ok(())
}

/// Removes the first bytes. A connection can stay for long after its largest message, so the memory for that does not.
fn remove_first(bytes: &mut Vec<u8>, count: usize) {
    const MOST_KEPT: usize = 64 << 10;

    bytes.drain(..count);
    if bytes.len() <= MOST_KEPT {
        bytes.shrink_to(MOST_KEPT);
    }
}

fn copy(bytes: &[u8]) -> Result<Vec<u8>, TryReserveError> {
    let mut copy = Vec::new();
    add(&mut copy, bytes)?;
    Ok(copy)
}

/// So many requests go on at once, each on a thread that waits in libcurl. The others wait for one of these. If all of these wait for a server of
/// the same program that asks others itself, nothing goes on any more. In Lute that needs four. Any number has this end, also without threads,
/// because a program can only have so many files and sockets open: often 1,024, and here each request takes a few of them.
const MOST_REQUESTS: usize = 64;

fn runtime() -> Result<&'static Runtime, Error> {
    static RUNTIME: LazyLock<io::Result<Runtime>> = LazyLock::new(|| {
        let mut builder = Builder::new_multi_thread();
        builder
            .worker_threads(1)
            .max_blocking_threads(MOST_REQUESTS)
            .thread_name("network")
            .enable_io()
            .enable_time()
            .build()
    });
    let runtime = RUNTIME.as_ref();
    runtime.map_err(|error| Error::Network(error.to_string()))
}

/// The names and values of headers, each name with its value behind it, as scripts pass them.
fn pairs<'a>(texts: &'a [&'a [u8]]) -> impl Iterator<Item = (&'a [u8], &'a [u8])> {
    let (pairs, _) = texts.as_chunks();
    pairs.iter().map(|&[name, value]| (name, value))
}

/// As a text of C, which ends before its first zero byte.
fn until_zero(text: &[u8]) -> &[u8] {
    let end = text.iter().position(|&byte| byte == 0);
    &text[..end.unwrap_or(text.len())]
}
