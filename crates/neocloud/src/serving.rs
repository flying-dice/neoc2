//! What `@lute/net/server` of an app calls. It opens no port: requests come from the server through a channel, and answers go back.
//!
//! A script knows a request only by its number. What is behind the numbers belongs to the thread, because each VM has one of its own.

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Instant,
};

use luau_vm::{Module, Offer, TextError, flush_output};
use tokio::sync::{Notify, Semaphore, oneshot};

use crate::{body::Body, library::module, query, queue::Queue};

pub const MODULE: Module = module(c"net_server", || {
    vec![
        Offer::new(c"listen", listen),
        Offer::new(c"close", close),
        Offer::new_async(c"next_request", next_request),
        Offer::new(c"request", request),
        Offer::new(c"waited", waited),
        Offer::new(c"respond", respond),
    ]
});

/// The same for `@neocloud/http`, whose requests are not those of Lute.
pub const PLATFORM_MODULE: Module = module(c"@neocloud-host/server", || {
    vec![
        Offer::new(c"listen", listen),
        Offer::new_async(c"next_request", next_request),
        Offer::new(c"received", received),
        Offer::new(c"waited", waited),
        Offer::new(c"respond", respond),
        Offer::new(c"param", param),
        Offer::new(c"lossy_text", |bytes: &[u8]| {
            String::from_utf8_lossy(bytes).into_owned()
        }),
    ]
});

pub struct Request {
    pub head: Head,
    pub body: Body,
    /// Dropped without an answer if the VM stops.
    pub answer: oneshot::Sender<Result<Answer, NoAnswer>>,
    /// When the server has got it. Its time counts from then.
    pub arrived: Instant,
}

pub struct Head {
    pub method: String,
    /// As it was sent, from the `/` behind the name of the app.
    pub path: String,
    /// With the `?`, or empty.
    pub query: String,
    /// The names are in lower case.
    pub headers: Vec<(String, Vec<u8>)>,
}

pub struct Answer {
    /// A number, and a text behind it.
    pub status: Vec<u8>,
    pub headers: Vec<(Vec<u8>, Vec<u8>)>,
    pub body: Body,
}

pub enum NoAnswer {
    /// The VM has stopped, or none is left.
    Stopped,
    TooLate,
    /// Too many requests wait already.
    Busy,
    LargeHead,
    /// Clients have not read enough of the other answers yet.
    NoRoom,
}

/// In bytes, with the names of the headers.
const LARGEST_HEAD: usize = 64 << 10;
const MOST_HEADERS: usize = 1000;

/// What the VM of this thread is connected to.
struct Connection {
    requests: Arc<Queue<Request>>,
    /// Of the server, for scripts that want to know theirs.
    port: u16,
    /// For answers that clients have not read yet. The app has it, also for its other VMs.
    room_for_answers: Arc<Semaphore>,
    on_serve: Box<dyn Fn()>,
    /// That the script has open.
    open: Option<Listening>,
    waiting: Unanswered,
}

/// Requests without an answer, by their numbers.
#[derive(Default)]
struct Unanswered {
    requests: HashMap<usize, Waiting>,
    /// With so many, some may be of clients that have gone.
    look_at: usize,
}

struct Waiting {
    /// The head and the body, until the script reads them.
    content: Option<(Head, Body)>,
    answer: oneshot::Sender<Result<Answer, NoAnswer>>,
    arrived: Instant,
}

impl Unanswered {
    /// A script need not answer, such as when it has closed the coroutine of a request. So this forgets those that nobody waits for any more. It looks for them only when
    /// there are twice as many as were left the last time, so that many requests cost no more than few.
    fn add(&mut self, number: usize, waiting: Waiting) {
        const LEAST: usize = 64;

        if self.requests.len() >= self.look_at.max(LEAST) {
            self.requests
                .retain(|_, waiting| !waiting.answer.is_closed());
            self.look_at = 2 * self.requests.len();
        }
        self.requests.insert(number, waiting);
    }
}

struct Listening {
    number: usize,
    closed: Rc<Notify>,
}

thread_local! {
    static CONNECTION: RefCell<Option<Connection>> = const { RefCell::new(None) };
}

/// Runs scripts whose `serve` gets these requests. `on_serve` is called each time that a script calls that.
pub fn connect<R>(
    requests: Arc<Queue<Request>>,
    port: u16,
    room_for_answers: Arc<Semaphore>,
    on_serve: impl Fn() + 'static,
    run: impl FnOnce() -> R,
) -> R {
    let connection = Connection {
        requests,
        port,
        room_for_answers,
        on_serve: Box::new(on_serve),
        open: None,
        waiting: Unanswered::default(),
    };
    CONNECTION.set(Some(connection));
    let result = run();
    // Whoever waits for an answer hears that there is none.
    CONNECTION.set(None);
    result
}

/// `None` outside of [`connect`], where no script runs.
fn with_connection<R>(ask: impl FnOnce(&mut Connection) -> R) -> Option<R> {
    CONNECTION.with_borrow_mut(|connection| connection.as_mut().map(ask))
}

/// Not used twice in the whole program, so that a number from an earlier VM of this thread is no other request.
fn next_number() -> usize {
    static LAST: AtomicUsize = AtomicUsize::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

/// A number for [`next_request`] and [`close`], and the port. The server has the address, so no script gives one.
fn listen() -> Result<(usize, u16), TextError> {
    let opened = with_connection(|connection| {
        if connection.open.is_some() {
            return None;
        }
        let number = next_number();
        connection.open = Some(Listening {
            number,
            closed: Rc::default(),
        });
        (connection.on_serve)();
        Some((number, connection.port))
    });
    opened
        .flatten()
        .ok_or_else(|| TextError("the app serves already".to_owned()))
}

/// `false` if the script has done that before.
fn close(server: usize) -> bool {
    let closed = with_connection(|connection| {
        let open = connection.open.take_if(|open| open.number == server)?;
        // For `next_request`, also if that is not called yet.
        open.closed.notify_one();
        Some(())
    });
    closed.flatten().is_some()
}

/// The number of the next request, or `None` when the script or the server does not want more.
async fn next_request(server: usize) -> Option<usize> {
    // What the app has printed waits in C's own buffer.
    flush_output();
    let open = with_connection(|connection| {
        let open = connection.open.as_ref()?;
        (open.number == server).then(|| (connection.requests.clone(), open.closed.clone()))
    });
    let (requests, closed) = open.flatten()?;
    let request = tokio::select! {
        biased;
        () = closed.notified() => None,
        request = requests.take() => request,
    };
    let Request {
        head,
        body,
        answer,
        arrived,
    } = request?;
    let number = next_number();
    let content = Some((head, body));
    let waiting = Waiting {
        content,
        answer,
        arrived,
    };
    with_connection(|connection| {
        connection.waiting.add(number, waiting);
    });
    Some(number)
}

/// The method, the path and the body, and then the names and values of the headers and of what is behind the `?`. This can be read once.
#[expect(clippy::type_complexity, reason = "scripts get these as four results")]
fn request(
    number: usize,
) -> Result<((String, String), (Vec<u8>, (Vec<Vec<u8>>, Vec<Vec<u8>>))), TextError> {
    let (head, body) = take_content(number)?;
    let query = query::read(head.query.into_bytes());
    Ok((
        (head.method, head.path),
        (body.content, (flat(head.headers), query)),
    ))
}

/// The method, the path, what is behind the `?`, the headers as in [`request`], and the body. This can be read once.
#[expect(clippy::type_complexity, reason = "scripts get these as five results")]
fn received(
    number: usize,
) -> Result<((String, String), (String, (Vec<Vec<u8>>, Vec<u8>))), TextError> {
    let (mut head, body) = take_content(number)?;
    if head.query.starts_with('?') {
        head.query.remove(0);
    }
    Ok((
        (head.method, head.path),
        (head.query, (flat(head.headers), body.content)),
    ))
}

fn take_content(number: usize) -> Result<(Head, Body), TextError> {
    let content =
        with_connection(|connection| connection.waiting.requests.get_mut(&number)?.content.take());
    content
        .flatten()
        .ok_or_else(|| TextError("the request is over".to_owned()))
}

/// Each name with its value behind it.
fn flat(headers: Vec<(String, Vec<u8>)>) -> Vec<Vec<u8>> {
    let headers = headers.into_iter();
    headers
        .flat_map(|(name, value)| [name.into_bytes(), value])
        .collect()
}

/// The first value with this name in a query, both decoded as in a form.
fn param(query: &[u8], name: &[u8]) -> Option<String> {
    let mut pairs = url::form_urlencoded::parse(query);
    let (_, value) = pairs.find(|(other, _)| other.as_bytes() == name)?;
    Some(value.into_owned())
}

/// For how many seconds the request has waited since the server got it, or 0 if there is none with this number.
fn waited(number: usize) -> f64 {
    let arrived =
        with_connection(|connection| Some(connection.waiting.requests.get(&number)?.arrived));
    arrived
        .flatten()
        .map_or(0.0, |arrived| arrived.elapsed().as_secs_f64())
}

/// `headers` has each name with its value behind it. Nothing happens if nobody waits any more.
fn respond(number: usize, status: &[u8], headers: Vec<&[u8]>, body: &[u8]) {
    let waiting = with_connection(|connection| {
        let waiting = connection.waiting.requests.remove(&number)?;
        Some((waiting.answer, connection.room_for_answers.clone()))
    });
    let Some((answer, room)) = waiting.flatten() else {
        return;
    };
    let _ = answer.send(copy_answer(Body::new(room), status, &headers, body));
}

/// Out of the VM, whose limit does not count it any more. A few bytes there can be the value of many headers, so this looks at the size before it copies.
fn copy_answer(
    mut copy: Body,
    status: &[u8],
    headers: &[&[u8]],
    body: &[u8],
) -> Result<Answer, NoAnswer> {
    let size = status.len() + headers.iter().map(|text| text.len()).sum::<usize>();
    let (headers, _) = headers.as_chunks();
    if size > LARGEST_HEAD || headers.len() > MOST_HEADERS {
        return Err(NoAnswer::LargeHead);
    }
    copy.add(body).ok_or(NoAnswer::NoRoom)?;
    let headers = headers
        .iter()
        .map(|[name, value]| (name.to_vec(), value.to_vec()));
    Ok(Answer {
        status: status.to_vec(),
        headers: headers.collect(),
        body: copy,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parameter_is_decoded_as_in_a_form() {
        let query = "q=red+pears%21&q=2&empty=&bare&%61b=c&bad=%zz%ff";
        for (name, value) in [
            ("q", Some("red pears!")),
            ("empty", Some("")),
            ("bare", Some("")),
            ("ab", Some("c")),
            ("bad", Some("%zz\u{fffd}")),
            ("other", None),
        ] {
            let found = param(query.as_bytes(), name.as_bytes());
            assert_eq!(found.as_deref(), value, "{name}");
        }
    }

    #[test]
    fn requests_that_nobody_waits_for_do_not_pile_up() {
        let mut unanswered = Unanswered::default();
        let (answer, _answered) = oneshot::channel();
        let waiting = |answer| Waiting {
            content: None,
            answer,
            arrived: Instant::now(),
        };
        unanswered.add(0, waiting(answer));
        for number in 1..10_000 {
            let (answer, _) = oneshot::channel();
            unanswered.add(number, waiting(answer));
        }
        assert!(unanswered.requests.len() < 100);
        assert!(unanswered.requests.contains_key(&0));
    }
}
