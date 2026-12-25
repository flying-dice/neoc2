use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

/// SHA-256 as 64 hexadecimal digits, as `sha256sum` prints it.
pub fn of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn is_valid(checksum: &str) -> bool {
    checksum.len() == 64
        && checksum
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// The checksums of files by their names, from what `sha256sum` prints for several. Some programs print them in upper case.
/// Without what is no checksum.
pub fn parse_list(list: &str) -> BTreeMap<&str, String> {
    let lines = list.lines().filter_map(|line| line.split_once(' '));
    // Behind the space is another one, or a `*` for a file that was read as it is.
    let entries = lines.filter_map(|(checksum, name)| {
        Some((
            name.strip_prefix([' ', '*'])?,
            checksum.to_ascii_lowercase(),
        ))
    });
    entries.filter(|(_, checksum)| is_valid(checksum)).collect()
}
