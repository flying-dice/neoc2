//! As little of HTTP as the scenarios need.

use std::{
    io::{Read, Write},
    net::TcpStream,
    time::Duration,
};

#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub head: String,
    pub body: String,
}

/// Sends only the head, and returns the connection, on which the body goes out and the answer comes. `head` has more lines, each with its line ending.
pub fn open(address: &str, method: &str, path: &str, head: &str) -> TcpStream {
    let mut stream = TcpStream::connect(address).unwrap();
    let timeout = Some(Duration::from_secs(30));
    stream.set_read_timeout(timeout).unwrap();
    let request =
        format!("{method} {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n{head}\r\n");
    stream.write_all(request.as_bytes()).unwrap();
    stream
}

/// `head` is as for [`open`].
pub fn request(address: &str, method: &str, path: &str, head: &str, body: &[u8]) -> Response {
    let mut stream = open(address, method, path, head);
    stream.write_all(body).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (head, body) = response.split_once("\r\n\r\n").expect("this is no HTTP");
    let status = head.split(' ').nth(1).unwrap();
    Response {
        status: status.parse().unwrap(),
        head: head.to_owned(),
        body: body.to_owned(),
    }
}
