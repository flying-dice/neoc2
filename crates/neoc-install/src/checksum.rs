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

/// Finds the checksum of a file in what `sha256sum` prints for several. Some programs print it in upper case. `None` also for
/// one that is no checksum.
pub fn find(list: &str, file: &str) -> Option<String> {
    list.lines()
        .filter_map(|line| line.split_once(' '))
        // Behind the space is another one, or a `*` for a file that was read as it is.
        .find(|(_, name)| name.strip_prefix([' ', '*']) == Some(file))
        .map(|(checksum, _)| checksum.to_ascii_lowercase())
        .filter(|checksum| is_valid(checksum))
}
