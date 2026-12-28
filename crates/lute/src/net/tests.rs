use std::{
    io::{Read, Write},
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

use super::{
    client::{self, Heads},
    runtime,
    websocket::{self, end_of_head},
};

fn values_of(lines: &str) -> Vec<String> {
    let mut heads = Heads::default();
    for line in lines.split_inclusive('\n') {
        match line.strip_prefix("> ") {
            Some(request) => heads.ask(request.as_bytes()),
            None => heads.add(line.as_bytes()),
        }
    }
    let headers = heads.of_first_answer().into_iter();
    let values = headers.map(|(_, value)| String::from_utf8(value).unwrap());
    values.collect()
}

/// Whatever words the proxy has for it, also if it first asks who that is, and wherever it comes.
#[test]
fn the_headers_are_not_those_of_a_proxy() {
    let proxy = "> CONNECT a:443 HTTP/1.1\r\nHTTP/1.1 407 Who\r\nA: asks\r\n\r\n> CONNECT a:443 HTTP/1.1\r\nHTTP/1.1 200 OK\r\nA: proxy\r\n\r\n";
    let first = "> GET / HTTP/1.1\r\nHTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 302 Found\r\nA: first\r\nA: too\r\n\r\n";
    let last = "> GET / HTTP/1.1\r\nHTTP/1.1 200 OK\r\nA: last\r\n\r\n";
    for answers in [
        [proxy, first, last],
        [first, proxy, last],
        [first, last, ""],
    ] {
        assert_eq!(values_of(&answers.concat()), ["first, too"], "{answers:?}");
    }
    assert_eq!(values_of(last), ["last"]);
}

/// Only four can ask at once. These here ask for something without an end, and then their script ends.
#[test]
fn nobody_waits_for_what_an_ended_script_has_asked() {
    let endless = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", endless.local_addr().unwrap());
    let script = thread::spawn(move || {
        for _ in 0..4 {
            websocket::connect(address.as_bytes(), Vec::new()).unwrap();
        }
        let accepted = (0..4).map(|_| endless.accept().unwrap().0);
        accepted.collect::<Vec<_>>()
    });
    let _connections = script.join().unwrap();

    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", other.local_addr().unwrap());
    thread::spawn(move || {
        let (mut socket, _) = other.accept().unwrap();
        let _ = socket.read(&mut [0; 1024]);
        let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\npears";
        socket.write_all(answer).unwrap();
    });
    let start = Instant::now();
    let request = client::request(address.as_bytes(), b"GET", b"", Vec::new());
    let ((body, status), _) = runtime().unwrap().block_on(request).unwrap();
    assert_eq!((body.as_slice(), status), (&b"pears"[..], 200));
    assert!(start.elapsed() < Duration::from_secs(20));
}

/// The script can hear of the end of a socket before it asks whether it is connected.
#[test]
fn the_reason_of_a_failure_waits_until_somebody_asks() {
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("ws://{}", free.local_addr().unwrap());
    drop(free);
    let socket = websocket::connect(address.as_bytes(), Vec::new()).unwrap();
    runtime().unwrap().block_on(async {
        let (kind, _) = websocket::next_event(socket).await.unwrap();
        assert_eq!(kind, "failed");
        let error = websocket::wait_for_connection(socket).await.unwrap_err();
        assert_eq!(
            error.to_string(),
            "websocket connect failed: Could not connect to server"
        );
    });
}

#[test]
fn a_head_can_end_its_lines_without_a_carriage_return() {
    assert_eq!(end_of_head(b"HTTP/1.1 101 A\nB: c\n\n\x81"), Some(21));
    assert_eq!(end_of_head(b"HTTP/1.1 101 A\r\nB: c\r\n\r\n\x81"), Some(24));
    assert_eq!(end_of_head(b"HTTP/1.1 101 A\nB: c\n"), None);
}
