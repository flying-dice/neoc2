//! Parts of an address (URL), as libcurl reads them. It has accepted those that come here.

use std::net::Ipv4Addr;

use super::until_zero;

/// Where the parts start and end.
pub struct Address<'a> {
    whole: &'a [u8],
    start_of_authority: usize,
    start_of_path: usize,
    end_of_path: usize,
}

impl<'a> Address<'a> {
    pub fn new(whole: &'a [u8]) -> Self {
        let whole = until_zero(whole);
        let is_in_scheme = |byte: &u8| byte.is_ascii_alphanumeric() || b"+-.".contains(byte);
        let scheme = whole.iter().take_while(|byte| is_in_scheme(byte)).count();
        let start_of_authority = if whole[scheme..].starts_with(b":/") {
            let slashes = whole[scheme + 1..].iter().take_while(|&&byte| byte == b'/');
            scheme + 1 + slashes.count()
        } else {
            0
        };
        let end = |start: usize, ends: &[u8]| {
            let rest = whole[start..].iter();
            start + rest.take_while(|byte| !ends.contains(byte)).count()
        };
        let start_of_path = end(start_of_authority, b"/?#");
        Self {
            whole,
            start_of_authority,
            start_of_path,
            end_of_path: end(start_of_path, b"?#"),
        }
    }

    /// Whether it starts with this and a colon.
    pub fn has_scheme(&self, scheme: &str) -> bool {
        let Some((start, [b':', ..])) = self.whole.split_at_checked(scheme.len()) else {
            return false;
        };
        start.eq_ignore_ascii_case(scheme.as_bytes())
    }

    /// For libcurl. Lute has an older one, which escapes in lower case what is no ASCII.
    pub fn escaped(&self) -> Vec<u8> {
        let mut escaped = self.whole[..self.start_of_path].to_vec();
        escaped.extend(self.escaped_path());
        escaped.extend(&self.whole[self.end_of_path..]);
        escaped
    }

    fn escaped_path(&self) -> Vec<u8> {
        let path = &self.whole[self.start_of_path..self.end_of_path];
        let mut escaped = Vec::with_capacity(path.len());
        for &byte in path {
            if byte.is_ascii() {
                escaped.push(byte);
            } else {
                escaped.extend(format!("%{byte:02x}").as_bytes());
            }
        }
        escaped
    }

    /// The name and the password, with the colon in between.
    pub fn user(&self) -> Option<Vec<u8>> {
        let (user, _) = self.split_authority();
        let user = user?;
        let colon = user.iter().position(|&byte| byte == b':');
        let (name, password) = user.split_at(colon.unwrap_or(user.len()));
        let password = password.strip_prefix(b":").unwrap_or_default();
        Some([unescape(name), unescape(password)].join(&b':'))
    }

    fn split_authority(&self) -> (Option<&'a [u8]>, &'a [u8]) {
        let authority = &self.whole[self.start_of_authority..self.start_of_path];
        match authority.iter().rposition(|&byte| byte == b'@') {
            Some(at) => (Some(&authority[..at]), &authority[at + 1..]),
            None => (None, authority),
        }
    }

    /// The host, and the port if it is not the usual one.
    pub fn host(&self, usual_port: u16) -> Vec<u8> {
        let (_, host) = self.split_authority();
        let colon = host.iter().rposition(|&byte| byte == b':');
        // The colons in brackets are of IPv6.
        let colon = colon.filter(|&colon| !host[colon..].contains(&b']'));
        let (name, port) = host.split_at(colon.unwrap_or(host.len()));
        let name = ipv4(name).map_or(name.to_vec(), |address| address.to_string().into_bytes());
        let port = port
            .strip_prefix(b":")
            .and_then(|port| str::from_utf8(port).ok());
        match port.and_then(|port| port.parse::<u16>().ok()) {
            Some(port) if port != usual_port => {
                [name.as_slice(), format!(":{port}").as_bytes()].concat()
            }
            _ => name,
        }
    }

    /// What a request asks for: the path without `.` and `..`, and what is behind the `?`.
    pub fn target(&self) -> Vec<u8> {
        let path = self.escaped_path();
        let mut parts: Vec<&[u8]> = Vec::new();
        let mut is_folder = true;
        for part in path.split(|&byte| byte == b'/').skip(1) {
            let plain = part.to_ascii_lowercase();
            let dots = String::from_utf8_lossy(&plain).replace("%2e", ".");
            is_folder = matches!(dots.as_str(), "." | "..");
            match dots.as_str() {
                "." => {}
                ".." => {
                    parts.pop();
                }
                _ => parts.push(part),
            }
        }
        let mut target = b"/".to_vec();
        target.extend(parts.join(&b'/'));
        if is_folder && !parts.is_empty() {
            target.push(b'/');
        }
        let query = self.whole[self.end_of_path..]
            .split(|&byte| byte == b'#')
            .next();
        target.extend(query.unwrap_or_default());
        target
    }
}

/// Also the short and the odd ways to write one, such as `127.1` and `0x7f000001`.
fn ipv4(name: &[u8]) -> Option<Ipv4Addr> {
    let parts = str::from_utf8(name).ok()?.split('.').map(|part| {
        let (digits, radix) = match part.strip_prefix("0x").or(part.strip_prefix("0X")) {
            Some(digits) => (digits, 16),
            None if part.starts_with('0') => (part, 8),
            None => (part, 10),
        };
        let is_number = digits.bytes().all(|digit| digit.is_ascii_hexdigit());
        is_number
            .then(|| u32::from_str_radix(digits, radix).ok())
            .flatten()
    });
    let parts = parts.collect::<Option<Vec<_>>>()?;
    let (last, bytes) = parts.split_last()?;
    let room = u32::MAX.checked_shr(8 * u32::try_from(bytes.len()).ok()?)?;
    if *last > room || bytes.iter().any(|&byte| byte > 0xff) {
        return None;
    }
    let bytes = bytes.iter().zip([24, 16, 8]);
    Some(
        bytes
            .fold(*last, |address, (byte, place)| address | byte << place)
            .into(),
    )
}

fn unescape(text: &[u8]) -> Vec<u8> {
    let mut plain = Vec::with_capacity(text.len());
    let mut rest = text;
    while let [byte, after @ ..] = rest {
        let escaped = (*byte == b'%')
            .then(|| after.split_first_chunk::<2>())
            .flatten();
        let number = escaped.and_then(|(digits, after)| {
            let digits = str::from_utf8(digits).ok()?;
            let is_number = digits.bytes().all(|digit| digit.is_ascii_hexdigit());
            let number = is_number.then(|| u8::from_str_radix(digits, 16));
            Some((number?.ok()?, after))
        });
        let (byte, after) = number.unwrap_or((*byte, after));
        plain.push(byte);
        rest = after;
    }
    plain
}
