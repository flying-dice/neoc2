//! Steps for an app that is asked while clients keep another app of the same server at it.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use cucumber::{given, then};

use crate::{World, client::request, cores};

/// Each sends one request after the other, until this is dropped or they are told to stop.
#[derive(Debug)]
pub struct Clients {
    stop: Arc<AtomicBool>,
    pub answered: Arc<AtomicUsize>,
    threads: Vec<JoinHandle<Vec<(u16, String)>>>,
}

impl Clients {
    pub fn start(count: usize, address: &str, path: &str) -> Self {
        let stop = Arc::<AtomicBool>::default();
        let answered = Arc::<AtomicUsize>::default();
        let threads = (0..count).map(|_| {
            let (stop, answered) = (stop.clone(), answered.clone());
            let (address, path) = (address.to_owned(), path.to_owned());
            thread::spawn(move || {
                let mut answers = Vec::new();
                while !stop.load(Relaxed) {
                    let response = request(&address, "GET", &path, "", b"");
                    answers.push((response.status, response.body));
                    answered.fetch_add(1, Relaxed);
                }
                answers
            })
        });
        let threads = threads.collect();
        Self {
            stop,
            answered,
            threads,
        }
    }

    /// The status and body of all answers, also of the requests that are still under way.
    pub fn stop(&mut self) -> Vec<(u16, String)> {
        self.stop.store(true, Relaxed);
        let threads = self.threads.drain(..);
        threads.flat_map(|thread| thread.join().unwrap()).collect()
    }
}

impl Drop for Clients {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

pub fn clients(world: &mut World) -> &mut Clients {
    world.clients.as_mut().expect("no clients ask")
}

/// Returns once the app has printed `at it` for each client, so that it is at all of their requests.
#[given(regex = "^(as many clients as there are cores|[0-9]+ clients) keep asking `(.+)`$")]
fn keep_asking(world: &mut World, clients: String, path: String) {
    const LONGEST_WAIT: Duration = Duration::from_secs(5);

    let count = clients.split(' ').next().unwrap();
    let count = count.parse().unwrap_or_else(|_| cores());
    world.clients = Some(Clients::start(count, &world.server().address(), &path));
    let start = Instant::now();
    let stdout = &world.server().stdout;
    while stdout.lock().unwrap().matches("at it").count() < count {
        assert!(start.elapsed() < LONGEST_WAIT, "not all have got there");
        thread::sleep(Duration::from_millis(10));
    }
}

/// Goes on for longer than `times`, if the clients do not have their answers by then.
#[then(
    regex = "^`GET (.+)` answers \"(.*)\" ([0-9]+) times within ([0-9]+) seconds each, while those clients (wait for their first answer|get at least ([0-9]+) more answers)$"
)]
fn answers_beside(
    world: &mut World,
    path: String,
    body: String,
    times: usize,
    seconds: u64,
    meanwhile: String,
    least: String,
) {
    /// For all of it. Far longer than it takes beside an app that holds nothing up.
    const LONGEST_WAIT: Duration = Duration::from_secs(20);

    // Empty if they are to wait.
    let least: Option<usize> = least.parse().ok();
    let answered = clients(world).answered.clone();
    // Some may have come before the first request here.
    let before = answered.load(Relaxed);
    let since = || answered.load(Relaxed) - before;
    let address = world.server().address();
    let start = Instant::now();
    let mut asked = 0;
    while asked < times || least.is_some_and(|least| since() < least) {
        let sent = Instant::now();
        let response = request(&address, "GET", &path, "", b"");
        let time = sent.elapsed();
        assert_eq!((response.status, &response.body), (200, &body));
        assert!(time < Duration::from_secs(seconds), "{time:?}");
        asked += 1;
        assert!(
            start.elapsed() < LONGEST_WAIT,
            "only {asked} answers, and {} of the clients",
            since()
        );
    }
    if least.is_none() {
        assert_eq!(answered.load(Relaxed), 0, "they did not {meanwhile}");
    }
}

#[then(regex = "^all that those clients get is ([0-9]+)$")]
fn clients_get(world: &mut World, status: u16) {
    let answers = clients(world).stop();
    assert!(
        answers.iter().all(|(other, _)| *other == status),
        "{answers:?}"
    );
}

#[then(regex = "^NeoCloud reports nothing about `(.+)`$")]
fn nothing_about(world: &mut World, app: String) {
    let stderr = world.server().stderr.lock().unwrap().clone();
    assert!(!stderr.contains(&format!("{app}: ")), "{stderr}");
}
