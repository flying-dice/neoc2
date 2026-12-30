//! What GitHub's public pages answer, for packages that only exist in a test. It stands for every other server too.

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

use flate2::{Compression, write::GzEncoder};
use sha2::{Digest, Sha256};
use tar::{Builder, Header};

#[derive(Debug)]
pub struct GitHub {
    pub url: String,
    pages: Arc<Mutex<HashMap<String, Page>>>,
    /// The paths that were asked for.
    requests: Arc<Mutex<Vec<String>>>,
    ends: Arc<AtomicBool>,
    server: Option<JoinHandle<()>>,
}

impl Drop for GitHub {
    fn drop(&mut self) {
        self.ends.store(true, Ordering::Relaxed);
        // It waits for a connection, so it gets one.
        let address = self.url.trim_start_matches("http://");
        if TcpStream::connect(address).is_ok()
            && let Some(server) = self.server.take()
        {
            let _ = server.join();
        }
    }
}

#[derive(Clone, Debug)]
enum Page {
    Content(Vec<u8>),
    /// Leads to another path.
    Redirect(String),
}

impl GitHub {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let pages = Arc::new(Mutex::new(HashMap::new()));
        let served = Arc::clone(&pages);
        let requests = Arc::new(Mutex::new(Vec::new()));
        let asked = Arc::clone(&requests);
        let ends = Arc::new(AtomicBool::new(false));
        let ended = Arc::clone(&ends);
        let server = thread::spawn(move || {
            for connection in listener.incoming() {
                if ended.load(Ordering::Relaxed) {
                    break;
                }
                answer(&connection.unwrap(), &served.lock().unwrap(), &asked);
            }
        });
        Self {
            url,
            pages,
            requests,
            ends,
            server: Some(server),
        }
    }

    pub fn forget_requests(&self) {
        self.requests.lock().unwrap().clear();
    }

    /// Whether a path with this in it was asked for, since the last time that the requests were forgotten.
    pub fn was_asked_for(&self, part: &str) -> bool {
        let requests = self.requests.lock().unwrap();
        requests.iter().any(|path| path.contains(part))
    }

    /// An archive or a file of a Git repository at any path.
    pub fn serve(&self, path: &str, content: Vec<u8>) {
        self.set(path.to_owned(), Page::Content(content));
    }

    fn set(&self, path: String, page: Page) {
        self.pages.lock().unwrap().insert(path, page);
    }

    /// The newest call makes the latest release.
    pub fn release(&self, repository: &str, tag: &str, files: &[(String, String)]) {
        self.set(
            format!("/{repository}/archive/refs/tags/{tag}.tar.gz"),
            Page::Content(archive(files)),
        );
        let page = format!("/{repository}/releases/tag/{tag}");
        self.set(page.clone(), Page::Content(b"<html>".into()));
        self.set(
            format!("/{repository}/releases/latest"),
            Page::Redirect(page),
        );
    }

    /// Adds these files to a release, each with its name and content, and a list of checksums. They match if
    /// `content_for_checksum` returns the content unchanged.
    pub fn add_assets(
        &self,
        repository: &str,
        tag: &str,
        files: &[(String, Vec<u8>)],
        content_for_checksum: impl Fn(&[u8]) -> Vec<u8>,
    ) {
        let folder = format!("/{repository}/releases/download/{tag}");
        let mut checksums = String::new();
        for (name, content) in files {
            let checksum = Sha256::digest(content_for_checksum(content));
            let checksum: String = checksum.iter().map(|byte| format!("{byte:02x}")).collect();
            checksums += &format!("{checksum}  {name}\n");
            self.set(format!("{folder}/{name}"), Page::Content(content.clone()));
        }
        self.set(
            format!("{folder}/SHA256SUMS"),
            Page::Content(checksums.into()),
        );
    }
}

fn answer(
    mut connection: &TcpStream,
    pages: &HashMap<String, Page>,
    requests: &Mutex<Vec<String>>,
) {
    let mut lines = BufReader::new(connection).lines().map_while(Result::ok);
    let request = lines.next().unwrap_or_default();
    lines.take_while(|line| !line.is_empty()).for_each(drop);
    let path = request.split(' ').nth(1).unwrap_or_default();
    let path = path.split('?').next().unwrap_or_default();
    // Before the answer, so that whoever has that finds the request.
    requests.lock().unwrap().push(path.to_owned());
    let (status, header, content) = match pages.get(path) {
        Some(Page::Content(content)) => ("200 OK", String::new(), content.as_slice()),
        Some(Page::Redirect(to)) => ("302 Found", format!("Location: {to}\r\n"), &b""[..]),
        None => ("404 Not Found", String::new(), &b""[..]),
    };
    let length = content.len();
    let head = format!(
        "HTTP/1.1 {status}\r\n{header}Content-Length: {length}\r\nConnection: close\r\n\r\n"
    );
    // The client may be gone.
    let _ = connection.write_all(&[head.as_bytes(), content].concat());
}

/// As GitHub makes it, with everything in one folder.
pub fn archive(files: &[(String, String)]) -> Vec<u8> {
    let mut builder = Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for (path, content) in files {
        let path = format!("package/{path}");
        let mut header = Header::new_gnu();
        // `set_path` refuses a path that a hostile archive can have.
        header.as_mut_bytes()[..path.len()].copy_from_slice(path.as_bytes());
        header.set_size(content.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append(&header, content.as_bytes()).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}
