use std::{
    io::{ErrorKind, Read, Write},
    net::TcpStream,
    sync::Arc,
};

use rustls::pki_types::pem::PemObject;
use tempfile::TempDir;

use super::{
    client, server,
    socket::{self, Event},
};

/// Runs it as `neoc` runs a script: on one thread, with its handles.
fn run(script: impl Future<Output = ()>) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(script);
}

fn serve() -> (usize, u16) {
    server::serve("127.0.0.1", 0, false, true, None).unwrap()
}

/// The handles of both ends of a new WebSocket.
async fn connect(server: usize, port: u16) -> (usize, usize) {
    let url = format!("ws://127.0.0.1:{port}");
    let accept = async {
        let (kind, request, ..) = server::next_event(server).await.unwrap();
        assert_eq!(kind, "request");
        assert!(server::upgrade(request));
        assert!(!server::upgrade(request));
        let (kind, there, ..) = server::next_event(server).await.unwrap();
        assert_eq!(kind, "open");
        there
    };
    let headers = vec![&b"Sec-WebSocket-Protocol"[..], b"fruit"];
    let (here, there) = tokio::join!(client::connect(&url, headers), accept);
    (here.unwrap(), there)
}

fn about_close((kind, _, _, reason, code): Event) -> (String, u16, String) {
    (kind, code, String::from_utf8(reason).unwrap())
}

#[test]
fn a_long_reason_is_cut_off_for_the_other_side() {
    run(async {
        let (server, port) = serve();
        let (here, there) = connect(server, port).await;
        let reason = "ä".repeat(100);
        assert!(socket::close(there, 4001, &reason));
        let own = about_close(server::next_event(server).await.unwrap());
        assert_eq!(own, ("close".to_owned(), 4001, reason));
        let other = about_close(client::next_event(here).await.unwrap());
        assert_eq!(other, ("close".to_owned(), 4001, "ä".repeat(61)));
        assert!(!socket::close(there, 1000, ""));
        assert_eq!(socket::send(here, b"late", true).unwrap(), 0.0);
        let refused = client::next_event(here).await.unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::NotConnected);
    });
}

#[test]
fn who_sends_more_than_goes_out_hears_when_all_is_sent() {
    run(async {
        let (server, port) = serve();
        let (here, there) = connect(server, port).await;
        let part = vec![0; 8 << 20];
        // Nobody reads yet, so most of it waits.
        assert_eq!(
            socket::send(there, &part, false).unwrap(),
            part.len() as f64
        );
        let mut sent = 1;
        // How many it takes until no more can wait depends on how much has gone out already.
        while socket::send(there, &part, false).unwrap() != 0.0 {
            sent += 1;
            assert!(sent < 100);
        }
        for _ in 0..sent {
            let (kind, _, _, bytes, _) = client::next_event(here).await.unwrap();
            assert_eq!((&*kind, bytes.len()), ("bytes", part.len()));
        }
        let (kind, socket, ..) = server::next_event(server).await.unwrap();
        assert_eq!((&*kind, socket), ("drain", there));
        assert_eq!(socket::send(there, b"", true).unwrap(), 1.0);
    });
}

#[test]
fn a_text_must_be_utf_8() {
    run(async {
        let (server, port) = serve();
        let (here, _) = connect(server, port).await;
        let refused = socket::send(here, b"\xff", true).unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::InvalidData);
    });
}

#[test]
fn a_server_that_closes_ends_its_sockets_and_frees_its_port() {
    run(async {
        let (server, port) = serve();
        let (here, there) = connect(server, port).await;
        assert!(server::close(server));
        let (other, _) = server::serve("127.0.0.1", port, false, false, None).unwrap();
        let (kind, socket, _, _, code) = server::next_event(server).await.unwrap();
        assert_eq!((&*kind, socket, code), ("close", there, 1006));
        assert_eq!(server::next_event(server).await.unwrap().0, "end");
        assert_eq!(client::next_event(here).await.unwrap().0, "error");
        let end = about_close(client::next_event(here).await.unwrap());
        assert_eq!(end, ("close".to_owned(), 1006, String::new()));
        assert!(!server::close(server));
        assert!(server::close(other));
    });
}

#[test]
fn a_port_has_two_servers_only_if_both_say_so() {
    let serve =
        |port, can_share_port| server::serve("127.0.0.1", port, can_share_port, false, None);
    run(async {
        let (_, port) = serve(0, false).unwrap();
        let refused = serve(port, false).unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::AddrInUse);
        let (_, port) = serve(0, true).unwrap();
        serve(port, true).unwrap();
    });
}

/// What a server answers to this text, until it closes the connection.
fn answer_to(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

#[test]
fn the_length_of_an_answer_is_the_one_of_its_body() {
    run(async {
        let (server, port) = serve();
        let request = "GET /a?b HTTP/1.1\r\nHost: shop\r\nConnection: close\r\n\r\n";
        let answer = std::thread::spawn(move || answer_to(port, request));
        let (_, request, texts, _, _) = server::next_event(server).await.unwrap();
        assert_eq!(texts[..3], [&b"GET"[..], b"/a", b"?b"]);
        assert!(!server::upgrade(request));
        for status in [0, 101, 199, 1000] {
            let refused = server::respond(request, status, Vec::new(), b"").unwrap_err();
            assert_eq!(refused.kind(), ErrorKind::InvalidInput);
        }
        let split = vec![&b"X-A"[..], b"1\r\nX-B: 2"];
        assert!(server::respond(request, 200, split, b"").is_err());
        let headers = vec![
            &b"Content-Length"[..],
            b"3",
            b"Transfer-Encoding",
            b"chunked",
        ];
        assert!(server::respond(request, 299, headers, b"pears").unwrap());
        assert!(!server::respond(request, 200, Vec::new(), b"").unwrap());
        let answer = answer.join().unwrap().to_lowercase();
        assert!(answer.starts_with("http/1.1 299"), "{answer}");
        assert!(answer.contains("content-length: 5\r\n"), "{answer}");
        assert!(!answer.contains("chunked"), "{answer}");
        assert!(answer.ends_with("\r\n\r\npears"), "{answer}");
    });
}

#[test]
fn a_server_encrypts_with_its_certificate() {
    let signed = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
    let folder = TempDir::new().unwrap();
    let path = |name| folder.path().join(name).to_str().unwrap().to_owned();
    let (certificate, key, encrypted) = (path("certificate"), path("key"), path("encrypted"));
    std::fs::write(&certificate, signed.cert.pem()).unwrap();
    std::fs::write(&key, signed.signing_key.serialize_pem()).unwrap();
    let document = signed.signing_key.serialize_der();
    let document = pkcs8::PrivateKeyInfoRef::try_from(&*document).unwrap();
    let document = document.encrypt("pears").unwrap();
    let document = document.to_pem("ENCRYPTED PRIVATE KEY", pkcs8::LineEnding::LF);
    std::fs::write(&encrypted, document.unwrap()).unwrap();

    let read = |certificate: &str, key: &str, passphrase: Option<&str>| {
        let passphrase = passphrase.map(str::as_bytes);
        server::read_encryption(certificate.as_bytes(), key.as_bytes(), passphrase, None)
    };
    let serve = |encryption| server::serve("127.0.0.1", 0, false, false, Some(encryption));
    assert!(read(&certificate, &encrypted, Some("plums")).is_err());
    assert!(read(&key, &key, None).is_err());
    for (key, passphrase) in [(&key, None), (&encrypted, Some("pears"))] {
        run(async {
            let encryption = read(&certificate, key, passphrase).unwrap();
            let (server, port) = serve(encryption).unwrap();
            assert_eq!(
                serve(encryption).unwrap_err().kind(),
                ErrorKind::InvalidInput
            );
            let pem = signed.cert.pem();
            let status = std::thread::spawn(move || first_line_with_encryption(port, &pem));
            let (_, request, ..) = server::next_event(server).await.unwrap();
            assert!(server::respond(request, 204, Vec::new(), b"").unwrap());
            assert_eq!(status.join().unwrap(), "HTTP/1.1 204 No Content");
        });
    }
}

fn first_line_with_encryption(port: u16, certificate: &str) -> String {
    let mut roots = rustls::RootCertStore::empty();
    let certificate = rustls::pki_types::CertificateDer::from_pem_slice(certificate.as_bytes());
    roots.add(certificate.unwrap()).unwrap();
    let config = rustls::ClientConfig::builder_with_provider(super::tls::provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = "localhost".try_into().unwrap();
    let connection = rustls::ClientConnection::new(Arc::new(config), name).unwrap();
    let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut stream = rustls::StreamOwned::new(connection, stream);
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .unwrap();
    let mut part = [0; 1024];
    let size = stream.read(&mut part).unwrap();
    let answer = String::from_utf8_lossy(&part[..size]);
    answer.lines().next().unwrap().to_owned()
}
