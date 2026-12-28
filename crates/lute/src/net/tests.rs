use super::{client::Heads, websocket::end_of_head};

fn values_of(lines: &str, used_proxy: bool) -> Vec<String> {
    let mut heads = Heads::default();
    lines
        .split_inclusive('\n')
        .for_each(|line| heads.add(line.as_bytes()));
    let headers = heads.of_first_answer(used_proxy).into_iter();
    let values = headers.map(|(_, value)| String::from_utf8(value).unwrap());
    values.collect()
}

/// Whatever words the proxy has for it, and also if it first asks who that is.
#[test]
fn the_headers_are_not_those_of_a_proxy() {
    let asks = "HTTP/1.1 407 Who\r\nA: asks\r\n\r\n";
    let agrees = "HTTP/1.1 200 OK\r\nA: proxy\r\n\r\n";
    let answers = "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 302 Found\r\nA: first\r\nA: too\r\n\r\nHTTP/1.1 200 OK\r\nA: last\r\n\r\n";
    assert_eq!(
        values_of(&[asks, agrees, answers].concat(), true),
        ["first, too"]
    );
    assert_eq!(values_of(answers, false), ["first, too"]);
    assert_eq!(values_of(agrees, false), ["proxy"]);
}

#[test]
fn a_head_can_end_its_lines_without_a_carriage_return() {
    assert_eq!(end_of_head(b"HTTP/1.1 101 A\nB: c\n\n\x81"), Some(21));
    assert_eq!(end_of_head(b"HTTP/1.1 101 A\r\nB: c\r\n\r\n\x81"), Some(24));
    assert_eq!(end_of_head(b"HTTP/1.1 101 A\nB: c\n"), None);
}
