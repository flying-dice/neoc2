//! HTTP and WebSockets, both to ask others and to answer them.
//!
//! What waits for the network runs on a thread of its own, which all scripts share. So a script that is busy does not keep the others
//! waiting. Its own thread gets what happens, one after the other, from an async function that it calls again and again.

mod address;
mod buffer;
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

use std::{collections::TryReserveError, io, sync::LazyLock, time::Duration};

use tokio::{
    runtime::{Builder, Runtime},
    sync::{Mutex, Semaphore, SemaphorePermit},
    time::timeout,
};

use crate::error::Error;

/// Adds what has come. How much that is, others say, so there may be no memory for it.
fn add(all: &mut Vec<u8>, more: &[u8]) -> Result<(), TryReserveError> {
    all.try_reserve(more.len())?;
    all.extend(more);
    Ok(())
}

fn copy(bytes: &[u8]) -> Result<Vec<u8>, TryReserveError> {
    let mut copy = Vec::new();
    add(&mut copy, bytes)?;
    Ok(copy)
}

/// So many requests go on at once, each on a thread that waits in libcurl. The others wait for one of these, in their order.
const USUAL_REQUESTS: usize = 64;

/// The next request waits no longer than this. All that go on may wait for a server of the same program that asks others itself, which is among those
/// that wait. In Lute, where only four go on at once, that hangs.
const LONGEST_WAIT: Duration = Duration::from_secs(1);

/// Waits until one more request may go on. It counts until the result is dropped, if it is one of the usual ones.
///
/// So the number of requests has no limit but the files that the program can have open. Without one, a request fails.
async fn room_for_request() -> Option<SemaphorePermit<'static>> {
    static ROOM: Semaphore = Semaphore::const_new(USUAL_REQUESTS);
    static IS_NEXT: Mutex<()> = Mutex::const_new(());

    let _is_next = IS_NEXT.lock().await;
    timeout(LONGEST_WAIT, ROOM.acquire()).await.ok()?.ok()
}

fn runtime() -> Result<&'static Runtime, Error> {
    static RUNTIME: LazyLock<io::Result<Runtime>> = LazyLock::new(|| {
        let mut builder = Builder::new_multi_thread();
        builder
            .worker_threads(1)
            // `room_for_request` says how many are used.
            .max_blocking_threads(usize::MAX >> 4)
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
