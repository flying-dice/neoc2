//! Tells code that does nothing from code that does, so that nobody takes the one for a success of the other.

/// Whether there is anything besides spaces and comments. What is not valid Luau counts, because Luau has an error for that.
pub fn has_code(source: &[u8]) -> bool {
    // Luau stops at the first NUL, including in a line comment.
    let end = source
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(source.len());
    let mut rest = source[..end].trim_ascii_start();
    while let Some(comment) = rest.strip_prefix(b"--") {
        let Some(behind) = behind_comment(comment) else {
            return true;
        };
        rest = behind.trim_ascii_start();
    }
    !rest.is_empty()
}

/// What follows the comment that starts with this, behind its `--`. `None` if it is a long one without an end.
fn behind_comment(comment: &[u8]) -> Option<&[u8]> {
    if let Some(inner) = comment.strip_prefix(b"[") {
        let level = inner.iter().take_while(|&&byte| byte == b'=').count();
        if inner.get(level) == Some(&b'[') {
            let end = [&b"]"[..], &inner[..level], b"]"].concat();
            let place = inner.windows(end.len()).position(|part| part == end)?;
            return Some(&inner[place + end.len()..]);
        }
    }
    let end = comment
        .iter()
        .position(|&byte| matches!(byte, b'\n' | b'\r'));
    Some(&comment[end.unwrap_or(comment.len())..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_and_comments_are_no_code() {
        for source in [
            "",
            " \r\n\t",
            "--",
            "\0\0",
            "-- heading\0\nprint(1)",
            "--!strict\r\n-- print(1)",
            "--[[ print(1)\nprint(2) ]]",
            "--[==[ ]] ]=] ]==] -- more",
            "--[= no long one\n",
        ] {
            assert!(!has_code(source.as_bytes()), "{source:?}");
        }
    }

    #[test]
    fn all_else_is_code() {
        for source in [
            "print(1)",
            "-- first\nprint(1)",
            "-- first\rprint(1)",
            "--[[ first ]] print(1)",
            "--[=[ ]] ]=]print(1)",
            "--[= no long one\nprint(1)",
            "--[[ without an end",
            "- -",
        ] {
            assert!(has_code(source.as_bytes()), "{source:?}");
        }
    }
}
