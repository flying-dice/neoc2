use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use openssl::{
    asn1::Asn1Time,
    hash::MessageDigest,
    pkey::PKey,
    rsa::Rsa,
    ssl::{Ssl, SslContext, SslMethod},
    x509::{X509, X509Name},
};

use super::{
    USUAL_REQUESTS,
    buffer::Buffer,
    client::{self, Heads},
    http::{Parser, Part, Refusal},
    runtime, tls,
    transport::Transport,
    websocket::{self, end_of_head},
};
use crate::{environment, os_text};

/// Only the network of this computer.
fn use_no_proxy() {
    environment::set(b"no_proxy", Some(b"*")).unwrap();
}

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
    let of_script = "> CONNECT /pears HTTP/1.1\r\nHTTP/1.1 405 No\r\nA: no\r\n\r\n";
    assert_eq!(values_of(of_script), ["no"]);
}

/// These requests take all the usual places and have no end, but their script ends.
#[test]
fn nobody_waits_for_what_an_ended_script_has_asked() {
    use_no_proxy();
    let endless = TcpListener::bind("127.0.0.1:0").unwrap();
    endless.set_nonblocking(true).unwrap();
    let address = format!("http://{}", endless.local_addr().unwrap());
    let script = thread::spawn(move || {
        for _ in 0..USUAL_REQUESTS {
            websocket::connect(address.as_bytes(), Vec::new()).unwrap();
        }
        let start = Instant::now();
        let mut accepted = Vec::new();
        while accepted.len() < USUAL_REQUESTS {
            match endless.accept() {
                Ok((socket, _)) => accepted.push(socket),
                Err(error) => assert!(start.elapsed() < Duration::from_secs(20), "{error}"),
            }
            thread::sleep(Duration::from_millis(1));
        }
        accepted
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
    use_no_proxy();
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

/// Where the network divides them does not count.
#[test]
fn requests_are_the_same_byte_by_byte() {
    let with_headers = |count: usize| {
        let headers = (1..count).map(|number| format!("H{number}: {number}\r\n"));
        let headers = headers.collect::<String>();
        format!("GET / HTTP/1.1\r\nHost: a\r\n{headers}\r\n")
    };
    let chunks = |chunks: &str| {
        format!("POST / HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n{chunks}")
    };
    for (request, expected) in [
        (with_headers(98), Ok(Vec::new())),
        (with_headers(99), Err(Refusal::HeadTooLarge)),
        (
            chunks("3 ;x=y\r\nabc\r\n2 \r\nde\r\n0 a\r\n\r\n"),
            Ok(b"abcde".to_vec()),
        ),
        (chunks("3;x\r\nabc\r\n"), Err(Refusal::BadRequest)),
    ] {
        for size in [1, request.len()] {
            let mut parser = Parser::default();
            let mut result = None;
            for part in request.as_bytes().chunks(size) {
                parser.input.add(part).unwrap();
                while result.is_none() {
                    match parser.next() {
                        Ok(None) => break,
                        Ok(Some(Part::Head(_))) => {}
                        Ok(Some(Part::Body(body))) => result = Some(Ok(body)),
                        Err(refusal) => result = Some(Err(refusal)),
                    }
                }
            }
            assert_eq!(result.as_ref(), Some(&expected), "{size}: {request}");
        }
    }
}

#[test]
fn a_head_can_end_its_lines_without_a_carriage_return() {
    assert_eq!(end_of_head(b"HTTP/1.1 101 A\nB: c\n\n\x81"), Some(21));
    assert_eq!(end_of_head(b"HTTP/1.1 101 A\r\nB: c\r\n\r\n\x81"), Some(24));
    assert_eq!(end_of_head(b"HTTP/1.1 101 A\nB: c\n"), None);
}

/// Longer texts move what still waits, which OpenSSL has to allow. The name of the file is no UTF-8 where the system allows that.
#[test]
fn an_encrypted_connection_loses_nothing_if_the_other_side_is_slow() {
    const LONGEST: usize = 4 << 20;

    let dir = tempfile::tempdir().unwrap();
    let mut name = dir.path().as_os_str().as_encoded_bytes().to_vec();
    name.extend(if cfg!(target_os = "linux") {
        &b"/\xff.pem"[..]
    } else {
        b"/both.pem"
    });
    fs::write(os_text::from_bytes(&name).unwrap(), certificate_with_key()).unwrap();
    let context = tls::context([&name, &name, b"", &name]).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (tell, is_all_written) = mpsc::channel();
    let client = thread::spawn(move || {
        let context = SslContext::builder(SslMethod::tls_client())
            .unwrap()
            .build();
        let socket = TcpStream::connect(address).unwrap();
        let ssl = Ssl::new(&context).unwrap();
        let mut stream = ssl.connect(socket).unwrap();
        stream.write_all(b"?").unwrap();
        is_all_written.recv().unwrap();
        let mut received = Vec::new();
        // The other side ends the connection without a goodbye, or with one.
        let _ = stream.read_to_end(&mut received);
        received
    });
    let (socket, _) = listener.accept().unwrap();
    socket.set_nonblocking(true).unwrap();
    let sent = runtime().unwrap().block_on(async {
        let socket = tokio::net::TcpStream::from_std(socket).unwrap();
        let transport = Transport::new(socket, Some(&context)).unwrap();
        let mut input = Buffer::default();
        while input.is_empty() {
            transport.read(&mut input).await.unwrap();
        }
        let mut sent = 0;
        while transport.write(&[1; 1000]).unwrap() == 0 {
            sent += 1000;
        }
        sent += 1000;
        for _ in 0..3 {
            transport.write(&vec![2; LONGEST]).unwrap();
            sent += LONGEST;
        }
        tell.send(()).unwrap();
        while transport.waiting() > 0 {
            transport.send_more().await.unwrap();
        }
        transport.end();
        let _ = transport.read(&mut input).await;
        sent
    });
    assert_eq!(client.join().unwrap().len(), sent);
}

/// Signed by itself.
fn certificate_with_key() -> Vec<u8> {
    let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let mut name = X509Name::builder().unwrap();
    name.append_entry_by_text("CN", "pears").unwrap();
    let name = name.build();
    let mut certificate = X509::builder().unwrap();
    certificate.set_subject_name(&name).unwrap();
    certificate.set_issuer_name(&name).unwrap();
    certificate.set_pubkey(&key).unwrap();
    let from = Asn1Time::days_from_now(0).unwrap();
    certificate.set_not_before(&from).unwrap();
    let until = Asn1Time::days_from_now(1).unwrap();
    certificate.set_not_after(&until).unwrap();
    certificate.sign(&key, MessageDigest::sha256()).unwrap();
    let certificate = certificate.build().to_pem().unwrap();
    [certificate, key.private_key_to_pem_pkcs8().unwrap()].concat()
}
