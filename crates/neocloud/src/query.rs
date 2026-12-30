//! What is behind the `?` of a request, read as Lute's server does with uWebSockets.

/// The name and the value of each pair. `query` starts with the `?`.
///
/// Values are decoded where they stand. So a name that is there twice has its first value both times, which is then decoded again.
pub fn read(mut query: Vec<u8>) -> Vec<Vec<u8>> {
    let mut pairs = Vec::new();
    let mut start = 1;
    while start < query.len() {
        let end = find(&query, b'&', start).unwrap_or(query.len());
        if let Some(equals) = find(&query[..end], b'=', start) {
            let name = query[start..equals].to_vec();
            let value = decoded_value(&mut query, &name);
            pairs.extend([name, value]);
        }
        start = end + 1;
    }
    pairs
}

fn find(bytes: &[u8], byte: u8, from: usize) -> Option<usize> {
    let place = bytes[from..].iter().position(|&other| other == byte)?;
    Some(from + place)
}

fn decoded_value(query: &mut [u8], name: &[u8]) -> Vec<u8> {
    let Some(first) = name.first() else {
        return Vec::new();
    };
    let mut start = 1;
    while start <= query.len() {
        let end = find(query, b'&', start).unwrap_or(query.len());
        if query[start..end].first() == Some(first) {
            // Whatever starts like the name and has no value ends the search.
            let Some(equals) = find(&query[..end], b'=', start) else {
                return Vec::new();
            };
            if query[start..equals] == *name {
                return decode(&mut query[equals + 1..end]);
            }
        }
        start = end + 1;
    }
    Vec::new()
}

fn decode(value: &mut [u8]) -> Vec<u8> {
    let (mut from, mut to) = (0, 0);
    while from < value.len() && value[from] != 0 {
        value[to] = match value[from] {
            b'%' => {
                let Some(&[first, second]) = value.get(from + 1..from + 3) else {
                    return Vec::new();
                };
                from += 2;
                (hexadecimal(first) * 16 + hexadecimal(second)) as u8
            }
            b'+' => b' ',
            byte => byte,
        };
        from += 1;
        to += 1;
    }
    if to < value.len() {
        value[to] = 0;
    }
    value[..to].to_vec()
}

/// Also has a number for what is no digit, as in uWebSockets.
fn hexadecimal(digit: u8) -> i32 {
    // Bytes are signed in C on most computers.
    let number = i32::from(digit as i8) - i32::from(b'0');
    if number > 9 {
        (number & 223) - 7
    } else {
        number
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_are_read_as_by_lute() {
        for (query, expected) in [
            ("", &[][..]),
            ("?", &[]),
            (
                "?fruit=red+pears&n=%41%2b",
                &["fruit", "red pears", "n", "A+"],
            ),
            ("?fruit", &[]),
            ("?fruit=", &["fruit", ""]),
            // An escape that breaks off takes the whole value.
            ("?fruit=a%4", &["fruit", ""]),
            // The first value, both times.
            ("?a=1&a=2", &["a", "1", "a", "1"]),
            // And decoded again.
            ("?a=%2541&a=2", &["a", "%41", "a", "A"]),
        ] {
            let pairs = read(query.into());
            let pairs = pairs.iter().map(|text| str::from_utf8(text).unwrap());
            assert_eq!(pairs.collect::<Vec<_>>(), expected, "{query}");
        }
    }
}
