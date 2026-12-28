//! A connection that both the thread of a script and the one of the network write to.

use std::{
    collections::TryReserveError,
    ffi::c_int,
    io::{self, Read, Write},
    mem,
    net::Shutdown,
    sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::Ordering},
};

use curl::easy::{Easy2, Handler, WriteError};
use openssl::ssl::{Ssl, SslContext, SslStream};
use socket2::{SockRef, Socket as RawSocket};
use tokio::{io::Interest, net::TcpStream, sync::Notify};

use super::{add, client::IsUnwanted};

/// If more bytes wait to be sent, there is no room.
const LONGEST_OUTPUT: usize = 64 << 10;

pub struct Transport {
    socket: Arc<TcpStream>,
    state: Mutex<State>,
    /// When there is something new to write, or when nothing more is to be written.
    has_changed: Notify,
}

struct State {
    stream: Stream,
    /// What the system has not taken yet.
    output: Vec<u8>,
    end: End,
}

#[derive(PartialEq)]
enum End {
    Open,
    AfterOutput,
    Reached,
}

enum Stream {
    Plain(Socket),
    Encrypted(Box<SslStream<Socket>>),
    Curl(CurlSocket),
}

/// A connection that libcurl has made. `socket` is the same one, only to see when there is something to do.
pub struct CurlSocket {
    pub easy: Easy2<Sockets>,
    pub socket: Arc<TcpStream>,
    /// libcurl may have read something already that `socket` does not show.
    pub is_new: bool,
}

/// All that libcurl has opened for a connection. It can try several addresses.
pub struct Sockets {
    opened: Vec<RawSocket>,
    is_unwanted: IsUnwanted,
}

impl Sockets {
    pub fn new(is_unwanted: IsUnwanted) -> Self {
        Self {
            opened: Vec::new(),
            is_unwanted,
        }
    }
}

impl CurlSocket {
    /// Finds the socket that libcurl uses, among those that it has opened.
    pub fn new(mut easy: Easy2<Sockets>) -> Option<Self> {
        let port = easy.local_port().ok()?;
        let mut sockets = mem::take(&mut easy.get_mut().opened).into_iter().rev();
        let socket = sockets.find(|socket| {
            let address = socket
                .local_addr()
                .ok()
                .and_then(|address| address.as_socket());
            address.is_some_and(|address| address.port() == port)
        })?;
        socket.set_nonblocking(true).ok()?;
        let socket = Arc::new(TcpStream::from_std(socket.into()).ok()?);
        Some(Self {
            easy,
            socket,
            is_new: true,
        })
    }
}

impl Handler for Sockets {
    /// Only for an answer that is not of WebSockets. In Lute, libcurl prints it, because nothing else is told to take it.
    fn write(&mut self, bytes: &[u8]) -> Result<usize, WriteError> {
        let mut output = io::stdout();
        let printed = output.write_all(bytes).and_then(|()| output.flush());
        Ok(if printed.is_ok() { bytes.len() } else { 0 })
    }

    fn progress(&mut self, _: f64, _: f64, _: f64, _: f64) -> bool {
        !self.is_unwanted.load(Ordering::Relaxed)
    }

    fn open_socket(
        &mut self,
        family: c_int,
        kind: c_int,
        protocol: c_int,
    ) -> Option<curl_sys::curl_socket_t> {
        let socket = RawSocket::new(family.into(), kind.into(), Some(protocol.into())).ok()?;
        self.opened.push(socket.try_clone().ok()?);
        #[cfg(unix)]
        return Some(std::os::fd::IntoRawFd::into_raw_fd(socket));
        #[cfg(windows)]
        return Some(std::os::windows::io::IntoRawSocket::into_raw_socket(socket) as _);
    }
}

impl Read for CurlSocket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut read = || self.easy.recv(buffer).map_err(from_curl);
        if self.is_new {
            self.is_new = false;
            return read();
        }
        self.socket.try_io(Interest::READABLE, read)
    }
}

impl Write for CurlSocket {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let write = || self.easy.send(bytes).map_err(from_curl);
        self.socket.try_io(Interest::WRITABLE, write)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn from_curl(error: curl::Error) -> io::Error {
    if error.is_again() {
        io::ErrorKind::WouldBlock.into()
    } else {
        io::Error::other(error)
    }
}

/// Never waits: what cannot be done at once is [`io::ErrorKind::WouldBlock`].
struct Socket(Arc<TcpStream>);

impl Read for Socket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.try_read(buffer)
    }
}

impl Write for Socket {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.try_write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Stream {
    fn as_dyn(&mut self) -> &mut dyn ReadWrite {
        match self {
            Self::Plain(socket) => socket,
            Self::Encrypted(stream) => &mut **stream,
            Self::Curl(socket) => socket,
        }
    }

    /// The other side can still send. If this fails, it has gone.
    fn end(&mut self) {
        let socket = match self {
            Self::Plain(socket) => &socket.0,
            Self::Encrypted(stream) => {
                let _ = stream.shutdown();
                &stream.get_ref().0
            }
            Self::Curl(curl) => &curl.socket,
        };
        let _ = SockRef::from(&**socket).shutdown(Shutdown::Write);
    }
}

trait ReadWrite: Read + Write {}

impl<T: Read + Write> ReadWrite for T {}

impl State {
    /// Writes what the system takes now.
    fn flush(&mut self) -> io::Result<()> {
        const MOST_KEPT: usize = 64 << 10;

        let mut written = 0;
        let result = loop {
            if written == self.output.len() {
                break Ok(());
            }
            match self.stream.as_dyn().write(&self.output[written..]) {
                Ok(0) => break Err(io::ErrorKind::WriteZero.into()),
                Ok(more) => written += more,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break Ok(()),
                Err(error) => break Err(error),
            }
        };
        self.output.drain(..written);
        // A connection can stay for long after its largest message.
        if self.output.is_empty() && self.output.capacity() > MOST_KEPT {
            self.output = Vec::new();
        }
        result
    }
}

impl Transport {
    pub fn new(socket: TcpStream, encryption: Option<&SslContext>) -> io::Result<Self> {
        let socket = Arc::new(socket);
        let plain = Socket(socket.clone());
        let stream = match encryption {
            Some(context) => {
                let mut ssl = Ssl::new(context)?;
                // The first read or write does the handshake.
                ssl.set_accept_state();
                Stream::Encrypted(Box::new(SslStream::new(ssl, plain)?))
            }
            None => Stream::Plain(plain),
        };
        Ok(Self::with(socket, stream))
    }

    pub fn of_curl(curl: CurlSocket) -> Self {
        Self::with(curl.socket.clone(), Stream::Curl(curl))
    }

    fn with(socket: Arc<TcpStream>, stream: Stream) -> Self {
        Self {
            socket,
            state: Mutex::new(State {
                stream,
                output: Vec::new(),
                end: End::Open,
            }),
            has_changed: Notify::new(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How many bytes wait to be sent.
    pub fn waiting(&self) -> usize {
        self.state().output.len()
    }

    /// Whether so little waits that more can be added. Ask before an answer that the other side alone causes, such as one to a ping: otherwise
    /// who never reads could fill the memory.
    pub fn has_room(&self) -> bool {
        self.waiting() <= LONGEST_OUTPUT
    }

    /// Sends it now, or as soon as the other side takes more. Gives how much waits then.
    ///
    /// # Errors
    ///
    /// Without memory for it, the connection is closed, as the other side would miss something.
    pub fn write(&self, bytes: &[u8]) -> Result<usize, TryReserveError> {
        let mut state = self.state();
        let had_to_wait = !state.output.is_empty();
        if let Err(error) = add(&mut state.output, bytes) {
            drop(state);
            self.close();
            return Err(error);
        }
        // `run` meets an error again.
        if !had_to_wait && !state.output.is_empty() {
            let _ = state.flush();
        }
        let waiting = state.output.len();
        drop(state);
        if waiting > 0 {
            self.has_changed.notify_one();
        }
        Ok(waiting)
    }

    /// Nothing is sent behind what was written before.
    pub fn end(&self) {
        let mut state = self.state();
        if state.end == End::Open {
            state.end = End::AfterOutput;
        }
        drop(state);
        self.has_changed.notify_one();
    }

    /// Ends it in both directions, whatever waits.
    pub fn close(&self) {
        let _ = SockRef::from(&*self.socket).shutdown(Shutdown::Both);
    }

    /// Waits until the other side takes more of what waits.
    pub async fn send_more(&self) -> io::Result<()> {
        self.socket.writable().await?;
        self.state().flush()
    }

    /// Adds what comes to `input`, and sends what waits. The number of bytes that came, which is 0 at the end, or nothing if only the
    /// output has got shorter.
    pub async fn read(&self, input: &mut Vec<u8>) -> io::Result<Option<usize>> {
        const MOST_AT_ONCE: usize = 512 << 10;

        let mut buffer = [0; 16 << 10];
        let start = input.len();
        loop {
            let waiting = {
                let mut state = self.state();
                let before = state.output.len();
                state.flush()?;
                let after = state.output.len();
                if state.end == End::AfterOutput && after == 0 {
                    state.end = End::Reached;
                    state.stream.end();
                }
                if after < before {
                    return Ok(None);
                }
                // Several reads, as only that shows whether TLS still has something.
                loop {
                    match state.stream.as_dyn().read(&mut buffer) {
                        Ok(size) => {
                            add(input, &buffer[..size])?;
                            let come = input.len() - start;
                            if size == 0 || come >= MOST_AT_ONCE {
                                return Ok(Some(come));
                            }
                        }
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                        Err(_) if input.len() > start => break,
                        Err(error) => return Err(error),
                    }
                }
                after > 0
            };
            if input.len() > start {
                return Ok(Some(input.len() - start));
            }
            let interest = if waiting {
                Interest::READABLE | Interest::WRITABLE
            } else {
                Interest::READABLE
            };
            tokio::select! {
                ready = self.socket.ready(interest) => { ready?; }
                () = self.has_changed.notified() => {}
            }
        }
    }
}
