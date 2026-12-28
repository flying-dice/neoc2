//! Reads the requests that a client sends, by the rules of uWebSockets, which is the server in Lute: only HTTP/1.1, and what it refuses.

use super::buffer::Buffer;
use crate::MAX_TEXT_SIZE;

/// With the line of the request, which counts as one.
const MAX_HEADERS: usize = 100;
const MAX_SIZE_OF_HEAD: usize = 4096;

/// What a client asks for, before its body has come.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Head {
    pub method: Vec<u8>,
    pub target: Vec<u8>,
    /// The names are in lower case.
    pub headers: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Head {
    /// The first one with this name, or an empty text.
    pub fn header(&self, name: &str) -> &[u8] {
        self.find(name).unwrap_or_default()
    }

    fn find(&self, name: &str) -> Option<&[u8]> {
        let mut headers = self.headers.iter();
        let (_, value) = headers.find(|(other, _)| other == name.as_bytes())?;
        Some(value)
    }
}

#[derive(Debug, PartialEq)]
pub enum Part {
    Head(Head),
    /// All of the body of the last head, also if it is empty.
    Body(Vec<u8>),
}

/// The connection ends with one of these.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refusal {
    BadRequest,
    HeadTooLarge,
    WrongVersion,
}

impl Refusal {
    pub const fn response(self) -> &'static str {
        match self {
            Self::BadRequest => {
                "HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n<h1>Bad Request</h1><hr><i>uWebSockets/20 Server</i>"
            }
            Self::HeadTooLarge => {
                "HTTP/1.1 431 Request Header Fields Too Large\r\nConnection: close\r\n\r\n<h1>Request Header Fields Too Large</h1><hr><i>uWebSockets/20 Server</i>"
            }
            Self::WrongVersion => {
                "HTTP/1.1 505 HTTP Version Not Supported\r\nConnection: close\r\n\r\n<h1>HTTP Version Not Supported</h1><p>This server does not support HTTP/1.0.</p><hr><i>uWebSockets/20 Server</i>"
            }
        }
    }
}

#[derive(Default)]
enum Expected {
    #[default]
    Head,
    /// So many bytes are missing.
    Sized(usize),
    Chunks(Chunks),
}

#[derive(Default)]
pub struct Parser {
    /// What has come and is not used yet.
    pub input: Buffer,
    expected: Expected,
    body: Vec<u8>,
    /// Behind the last chunk is an empty line, which is not read before the next request.
    to_skip: usize,
}

impl Parser {
    /// The next part, or nothing if more has to come first.
    pub fn next(&mut self) -> Result<Option<Part>, Refusal> {
        match &mut self.expected {
            Expected::Head => {
                let skipped = self.to_skip.min(self.input.len());
                self.input.take(skipped);
                self.to_skip -= skipped;
                let Some((head, size)) = read_head(&self.input)? else {
                    let is_full = self.input.len() >= MAX_SIZE_OF_HEAD;
                    return if is_full {
                        Err(Refusal::HeadTooLarge)
                    } else {
                        Ok(None)
                    };
                };
                self.input.take(size);
                self.expected = expected_body(&head)?;
                Ok(Some(Part::Head(head)))
            }
            Expected::Sized(missing) => {
                let come = (*missing).min(self.input.len());
                add(&mut self.body, &self.input[..come])?;
                self.input.take(come);
                *missing -= come;
                Ok((*missing == 0).then(|| self.end_body()))
            }
            Expected::Chunks(chunks) => {
                let (used, is_last) = chunks.read(&self.input, &mut self.body)?;
                self.input.take(used);
                if is_last {
                    self.to_skip = 2;
                }
                Ok(is_last.then(|| self.end_body()))
            }
        }
    }

    fn end_body(&mut self) -> Part {
        self.expected = Expected::Head;
        Part::Body(std::mem::take(&mut self.body))
    }
}

/// A longer body than a text can be.
fn add(body: &mut Vec<u8>, more: &[u8]) -> Result<(), Refusal> {
    if body.len() + more.len() > MAX_TEXT_SIZE {
        return Err(Refusal::BadRequest);
    }
    super::add(body, more).map_err(|_| Refusal::BadRequest)
}

fn expected_body(head: &Head) -> Result<Expected, Refusal> {
    let size = head.header("content-length");
    // Whatever the encoding is, it is taken for chunks.
    if !head.header("transfer-encoding").is_empty() {
        return if size.is_empty() {
            Ok(Expected::Chunks(Chunks::default()))
        } else {
            Err(Refusal::BadRequest)
        };
    }
    let is_number = size.len() <= 18 && size.iter().all(u8::is_ascii_digit);
    if !is_number {
        return Err(Refusal::BadRequest);
    }
    let size = size
        .iter()
        .fold(0_u64, |size, digit| size * 10 + u64::from(digit - b'0'));
    Ok(Expected::Sized(usize::try_from(size).unwrap_or(usize::MAX)))
}

/// A head and its size in bytes. Nothing if it is not complete, or if there is something behind a carriage return that never completes it.
fn read_head(input: &[u8]) -> Result<Option<(Head, usize)>, Refusal> {
    let Some((mut head, mut place)) = read_line_of_request(input)? else {
        return Ok(None);
    };
    let at = |place: usize| input.get(place).copied();
    let mut last_has_come = false;
    for _ in 1..MAX_HEADERS - 1 {
        let start = place;
        while at(place).is_some_and(is_in_name) {
            place += 1;
        }
        match at(place) {
            Some(b':') => {}
            None => return Ok(None),
            Some(_) => return Err(Refusal::BadRequest),
        }
        let name = input[start..place].to_ascii_lowercase();
        place += 1;
        let start = place;
        while at(place).is_some_and(|byte| byte > 31 || byte == b'\t') {
            place += 1;
        }
        match (at(place), at(place + 1)) {
            (Some(b'\r'), Some(b'\n')) => {}
            (Some(b'\r') | None, _) => return Ok(None),
            _ => return Err(Refusal::BadRequest),
        }
        let value = input[start..place].trim_ascii();
        // One without a name hides all behind it.
        last_has_come |= name.is_empty();
        if !last_has_come {
            head.headers.push((name, value.to_vec()));
        }
        place += 2;
        match (at(place), at(place + 1)) {
            (Some(b'\r'), Some(b'\n')) => {
                let size = place + 2;
                check(&head, size)?;
                return Ok(Some((head, size)));
            }
            (None, _) | (Some(b'\r'), None) => return Ok(None),
            (Some(b'\r'), Some(_)) => return Err(Refusal::BadRequest),
            _ => {}
        }
    }
    Err(Refusal::HeadTooLarge)
}

fn check(head: &Head, size: usize) -> Result<(), Refusal> {
    let hosts = head.headers.iter().filter(|(name, _)| name == b"host");
    if size > MAX_SIZE_OF_HEAD {
        Err(Refusal::HeadTooLarge)
    } else if hosts.count() == 1 {
        Ok(())
    } else {
        Err(Refusal::BadRequest)
    }
}

const VERSION: &[u8] = b" HTTP/1.1\r\n";

fn read_line_of_request(input: &[u8]) -> Result<Option<(Head, usize)>, Refusal> {
    let end_of_word = |start: usize| {
        let rest = input[start..].iter();
        start + rest.take_while(|&&byte| byte > 32).count()
    };
    let end = end_of_word(0);
    if end + 1 >= input.len() || input[end] == b'\r' {
        return Ok(None);
    }
    if !input[end..].starts_with(b" /") {
        return Err(Refusal::WrongVersion);
    }
    let start = end + 1;
    let end_of_target = end_of_word(start);
    let rest = &input[end_of_target..];
    let come = rest.len().min(VERSION.len());
    if rest[..come] != VERSION[..come] {
        return Err(Refusal::WrongVersion);
    }
    if rest.len() <= VERSION.len() {
        return Ok(None);
    }
    let head = Head {
        method: input[..end].to_vec(),
        target: input[start..end_of_target].to_vec(),
        headers: Vec::new(),
    };
    Ok(Some((head, end_of_target + VERSION.len())))
}

fn is_in_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-~|`_^.+*!#$%&'".contains(&byte)
}

/// Where in the chunks of a body we are.
#[derive(Default)]
struct Chunks {
    /// The size of the chunk that is being read, or as much of it as has come.
    size: u64,
    /// The rest of its line does not count.
    has_all_digits: bool,
    is_size_known: bool,
}

impl Chunks {
    /// Adds the content to the body. Gives how many bytes were used, and whether that was the last chunk.
    fn read(&mut self, input: &[u8], body: &mut Vec<u8>) -> Result<(usize, bool), Refusal> {
        const LINE_END: u64 = 2;

        let mut used = 0;
        while used < input.len() {
            if !self.is_size_known {
                used += self.read_size(&input[used..])?;
                if self.is_size_known && self.size == LINE_END {
                    *self = Self::default();
                    return Ok((used, true));
                }
                continue;
            }
            let rest = &input[used..];
            let come = rest
                .len()
                .min(usize::try_from(self.size).unwrap_or(usize::MAX));
            let content = usize::try_from(self.size - LINE_END.min(self.size));
            add(body, &rest[..come.min(content.unwrap_or(usize::MAX))])?;
            used += come;
            self.size -= come as u64;
            if self.size == 0 {
                *self = Self::default();
            }
        }
        Ok((used, false))
    }

    /// Up to the end of the line. The size counts the end of the line behind the content too.
    fn read_size(&mut self, input: &[u8]) -> Result<usize, Refusal> {
        /// A size with one of these is so long that one more digit might not fit.
        const LONG: u64 = 0xf << 56;

        let mut used = 0;
        while !self.has_all_digits
            && let Some(&digit @ 33..) = input.get(used)
        {
            let value = match digit {
                b'a'.. => digit - b'a' + 10,
                b'A'.. => digit - b'A' + 10,
                _ => digit.wrapping_sub(b'0'),
            };
            // uWebSockets takes a `g` for 16.
            if value > 16 || self.size & LONG != 0 {
                return Err(Refusal::BadRequest);
            }
            self.size = self.size * 16 + u64::from(value);
            used += 1;
        }
        self.has_all_digits |= used < input.len();
        let Some(end) = input[used..].iter().position(|&byte| byte == b'\n') else {
            return Ok(input.len());
        };
        self.size += 2;
        self.is_size_known = true;
        Ok(used + end + 1)
    }
}
