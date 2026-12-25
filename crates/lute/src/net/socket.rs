//! One WebSocket, whichever side has opened it.

use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use futures_util::{
    SinkExt, StreamExt,
    stream::{SplitSink, SplitStream},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::mpsc::{Sender, UnboundedReceiver, UnboundedSender, unbounded_channel},
    time::timeout,
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Error as SocketError, Message, Utf8Bytes,
        protocol::{CloseFrame, WebSocketConfig, frame::coding::CloseCode},
    },
};

use crate::{MAX_TEXT_SIZE, error::Error, handles::Handles};

thread_local! {
    /// Those that a script can send to.
    static SOCKETS: RefCell<Handles<Socket>> = const { RefCell::new(Handles::new()) };
}

/// What a script sends goes through here to the thread of the network.
pub(super) struct Socket {
    sender: UnboundedSender<Outgoing>,
    queue: Arc<Queue>,
}

enum Outgoing {
    Message(Message),
    Close(u16, String),
}

/// What a script has sent and the network has not taken yet.
#[derive(Default)]
struct Queue {
    size: AtomicUsize,
    /// Whether the script was told that there is a queue, and so waits for its end.
    is_awaited: AtomicBool,
}

/// Up to here a message counts as sent.
const LONG_QUEUE: usize = 64 << 10;
/// No message is added to a queue that is longer.
const FULL_QUEUE: usize = 16 << 20;

/// What a script gets to know of a socket. The number is its handle.
pub(super) enum SocketEvent {
    /// A text or, if this is true, bytes.
    Message(usize, Vec<u8>, bool),
    /// All of a long queue is sent.
    Drain(usize),
    Error(usize, String),
    /// The last one, with the code and the reason.
    Close(usize, u16, String),
}

/// An event as a script gets it: what it is, the number of what it is about, some texts, a body, and a code.
pub type Event = (String, usize, Vec<Vec<u8>>, Vec<u8>, u16);

impl SocketEvent {
    /// For the thread of the script, which can use the socket until the last one.
    pub(super) fn for_script(self) -> Event {
        let event = |kind: &str, handle, body: Vec<u8>, code| {
            (kind.to_owned(), handle, Vec::new(), body, code)
        };
        match self {
            Self::Message(handle, text, false) => event("text", handle, text, 0),
            Self::Message(handle, bytes, true) => event("bytes", handle, bytes, 0),
            Self::Drain(handle) => event("drain", handle, Vec::new(), 0),
            Self::Error(handle, problem) => event("error", handle, problem.into(), 0),
            Self::Close(handle, code, reason) => {
                SOCKETS.with_borrow_mut(|sockets| sockets.remove(handle));
                event("close", handle, reason.into(), code)
            }
        }
    }
}

/// Sends a text, or bytes. Gives how many bytes it has, or 1 for none. That is -1 if they have to wait for others, and
/// then a `drain` comes when all are sent. It is 0 if they are not sent, because the socket is closed or too much waits.
pub fn send(socket: usize, data: &[u8], is_text: bool) -> Result<f64, Error> {
    SOCKETS.with_borrow(|sockets| {
        let open = sockets.get(socket);
        let Some(Socket { sender, queue }) = open.filter(|socket| !socket.sender.is_closed())
        else {
            return Ok(0.0);
        };
        let waiting = queue.size.load(Ordering::Acquire);
        if waiting > FULL_QUEUE {
            return Ok(0.0);
        }
        let message = if is_text {
            Message::Text(Utf8Bytes::try_from(data.to_vec()).map_err(|_| Error::TextNotUtf8)?)
        } else {
            Message::Binary(data.to_vec().into())
        };
        let is_long = waiting > LONG_QUEUE;
        if is_long {
            queue.is_awaited.store(true, Ordering::Release);
        }
        queue.size.fetch_add(data.len(), Ordering::AcqRel);
        if sender.send(Outgoing::Message(message)).is_err() {
            return Ok(0.0);
        }
        Ok(if is_long {
            -1.0
        } else {
            data.len().max(1) as f64
        })
    })
}

/// Closes it after everything that was sent before. The other side gets the code and the reason, of which a long one is cut
/// off. Whether it was open.
pub fn close(socket: usize, code: u16, reason: &str) -> bool {
    SOCKETS.with_borrow(|sockets| {
        let close = Outgoing::Close(code, reason.to_owned());
        sockets
            .get(socket)
            .is_some_and(|socket| socket.sender.send(close).is_ok())
    })
}

/// Lets the script on this thread use it.
pub(super) fn keep(handle: usize, socket: Socket) {
    SOCKETS.with_borrow_mut(|sockets| sockets.keep(handle, socket));
}

/// A socket for a script, and what its [`run`] takes from it.
pub(super) fn new() -> (Socket, FromScript) {
    let (sender, receiver) = unbounded_channel();
    let queue = Arc::new(Queue::default());
    let socket = Socket {
        sender,
        queue: queue.clone(),
    };
    (socket, FromScript { receiver, queue })
}

pub(super) struct FromScript {
    receiver: UnboundedReceiver<Outgoing>,
    queue: Arc<Queue>,
}

pub(super) fn config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(MAX_TEXT_SIZE))
        .max_frame_size(Some(MAX_TEXT_SIZE))
}

/// Everything that happens to a socket, until one of the two sides closes it or `stop` ends.
pub(super) async fn run<S, E>(
    stream: WebSocketStream<S>,
    handle: usize,
    from_script: FromScript,
    events: Sender<E>,
    code_without_one: u16,
    stop: impl Future,
) where
    S: AsyncRead + AsyncWrite + Unpin,
    E: From<SocketEvent>,
{
    let (mut sink, mut stream) = stream.split();
    let end = tokio::select! {
        end = receive(&mut stream, handle, &events, code_without_one) => end,
        end = send_all(&mut sink, handle, from_script, &events, code_without_one) => end,
        _ = stop => {
            let close = SocketEvent::Close(handle, 1006, String::new());
            let _ = events.send(close.into()).await;
            return;
        }
    };
    // To answer the last message of the other side, or to wait for its answer. Not for ever, as it may never come.
    const LONGEST_FAREWELL: Duration = Duration::from_secs(5);
    let _ = timeout(LONGEST_FAREWELL, sink.flush()).await;
    // If nobody receives them, the script has ended.
    if let Some(problem) = end.problem {
        let _ = events
            .send(SocketEvent::Error(handle, problem).into())
            .await;
    }
    let close = SocketEvent::Close(handle, end.code, end.reason);
    let _ = events.send(close.into()).await;
    // It is the last one, so nobody has to wait for more.
    drop(events);
    let farewell = async { while let Some(Ok(_)) = stream.next().await {} };
    let _ = timeout(LONGEST_FAREWELL, farewell).await;
}

struct End {
    problem: Option<String>,
    code: u16,
    reason: String,
}

impl End {
    fn closed(code: u16, reason: String) -> Self {
        Self {
            problem: None,
            code,
            reason,
        }
    }

    fn failed(error: &SocketError) -> Self {
        Self {
            problem: Some(error.to_string()),
            code: 1006,
            reason: String::new(),
        }
    }
}

async fn receive<S, E>(
    stream: &mut SplitStream<WebSocketStream<S>>,
    handle: usize,
    events: &Sender<E>,
    code_without_one: u16,
) -> End
where
    S: AsyncRead + AsyncWrite + Unpin,
    E: From<SocketEvent>,
{
    while let Some(message) = stream.next().await {
        let event = match message {
            Ok(Message::Text(text)) => {
                SocketEvent::Message(handle, text.as_bytes().to_vec(), false)
            }
            Ok(Message::Binary(bytes)) => SocketEvent::Message(handle, bytes.to_vec(), true),
            Ok(Message::Close(Some(CloseFrame { code, reason }))) => {
                return End::closed(code.into(), reason.to_string());
            }
            Ok(Message::Close(None)) => return End::closed(code_without_one, String::new()),
            // Their answers are not for scripts.
            Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_)) => continue,
            Err(error) => return End::failed(&error),
        };
        if events.send(event.into()).await.is_err() {
            break;
        }
    }
    End::closed(1006, String::new())
}

async fn send_all<S, E>(
    sink: &mut SplitSink<WebSocketStream<S>, Message>,
    handle: usize,
    mut from_script: FromScript,
    events: &Sender<E>,
    code_without_one: u16,
) -> End
where
    S: AsyncRead + AsyncWrite + Unpin,
    E: From<SocketEvent>,
{
    while let Some(outgoing) = from_script.receiver.recv().await {
        let message = match outgoing {
            Outgoing::Message(message) => message,
            Outgoing::Close(code, reason) => {
                let frame = close_frame(code, &reason);
                let code = if frame.is_some() {
                    code
                } else {
                    code_without_one
                };
                return match sink.send(Message::Close(frame)).await {
                    Ok(()) => End::closed(code, reason),
                    Err(error) => End::failed(&error),
                };
            }
        };
        let size = message.len();
        if let Err(error) = sink.send(message).await {
            return End::failed(&error);
        }
        let queue = &from_script.queue;
        let is_empty = queue.size.fetch_sub(size, Ordering::AcqRel) == size;
        if is_empty && queue.is_awaited.swap(false, Ordering::AcqRel) {
            let _ = events.send(SocketEvent::Drain(handle).into()).await;
        }
    }
    End::closed(1006, String::new())
}

/// Some codes only say that there was none, so they are not sent.
fn close_frame(code: u16, reason: &str) -> Option<CloseFrame> {
    // What is left of the 125 bytes of the frame behind the code.
    const LONGEST_REASON: usize = 123;

    let code = CloseCode::from(code);
    code.is_allowed().then(|| CloseFrame {
        code,
        reason: reason[..reason.floor_char_boundary(LONGEST_REASON)].into(),
    })
}
