//! The frames of a WebSocket (RFC 6455), without a network. What is a mistake differs between Lute's client and its server, so that is
//! left to them.

use std::collections::TryReserveError;

pub const CONTINUATION: u8 = 0;
pub const TEXT: u8 = 1;
pub const BINARY: u8 = 2;
pub const CLOSE: u8 = 8;
pub const PING: u8 = 9;
pub const PONG: u8 = 10;

/// Where the bytes of a frame start and what they are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Head {
    pub is_last: bool,
    /// The three bits that only extensions use, of which there are none here.
    pub has_reserved_bits: bool,
    pub kind: u8,
    pub is_masked: bool,
    pub size: u64,
    /// Behind it are the four bytes of the mask, if there is one, and then the content.
    pub size_of_head: usize,
}

/// Nothing if more bytes are needed.
pub fn read_head(bytes: &[u8]) -> Option<Head> {
    let &[first, second, ref rest @ ..] = bytes else {
        return None;
    };
    let (size, size_of_head) = match second & 0x7f {
        126 => (u16::from_be_bytes(*rest.first_chunk()?).into(), 4),
        127 => (u64::from_be_bytes(*rest.first_chunk()?), 10),
        size => (size.into(), 2),
    };
    Some(Head {
        is_last: first & 0x80 != 0,
        has_reserved_bits: first & 0x70 != 0,
        kind: first & 0x0f,
        is_masked: second & 0x80 != 0,
        size,
        size_of_head,
    })
}

/// A frame that is a whole message. There may be no memory for it, as the content is of any size.
pub fn whole(kind: u8, content: &[u8], mask: Option<[u8; 4]>) -> Result<Vec<u8>, TryReserveError> {
    const LONGEST_HEAD: usize = 14;

    let mut output = Vec::new();
    output.try_reserve_exact(LONGEST_HEAD + content.len())?;
    let is_masked = if mask.is_some() { 0x80 } else { 0 };
    output.push(0x80 | kind);
    match content.len() {
        size @ ..126 => output.push(is_masked | size as u8),
        size @ 126..=0xffff => {
            output.push(is_masked | 126);
            output.extend((size as u16).to_be_bytes());
        }
        size => {
            output.push(is_masked | 127);
            output.extend((size as u64).to_be_bytes());
        }
    }
    output.extend(mask.into_iter().flatten());
    let start = output.len();
    output.extend(content);
    apply_mask(&mut output[start..], mask.unwrap_or_default());
    Ok(output)
}

pub fn apply_mask(content: &mut [u8], mask: [u8; 4]) {
    if mask != [0; 4] {
        for (byte, mask) in content.iter_mut().zip(mask.iter().cycle()) {
            *byte ^= mask;
        }
    }
}

/// The code and the reason in the content of a frame that closes a socket, if there is a code.
pub fn read_close(content: &[u8]) -> Option<(u16, &[u8])> {
    let (code, reason) = content.split_first_chunk()?;
    Some((u16::from_be_bytes(*code), reason))
}
