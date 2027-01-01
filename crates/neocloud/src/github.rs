//! Gets the archive of an app from a public release on GitHub.
//!
//! No address comes from outside: each one is made here from checked names, and a redirect leads only to hosts that are
//! named here. Errors have no addresses in them, because one that GitHub redirects to is signed.

use std::{
    io::Read,
    time::{Duration, Instant},
};

use rustls::crypto::aws_lc_rs;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::task::spawn_blocking;
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig},
};
use url::Url;

const API_HOST: &str = "api.github.com";
const HOST: &str = "github.com";
/// Where GitHub keeps the files of releases.
const ASSET_HOSTS: [&str; 2] = [
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
const MOST_REDIRECTS: usize = 3;
/// In bytes, for the description of a release. One can have a long text and many files.
const LARGEST_METADATA: u64 = 2 << 20;
/// In bytes. The same as for an archive that is sent to the API.
pub const LARGEST_ARCHIVE: u64 = 8 << 20;
/// For all requests of one fetch together.
const LONGEST_FETCH: Duration = Duration::from_secs(120);
const LONGEST_OWNER: usize = 39;
const LONGEST_REPOSITORY: usize = 100;
const LONGEST_TAG: usize = 128;
const LONGEST_ASSET: usize = 255;

/// Which file of the releases of a repository is the app.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Source {
    owner: String,
    repository: String,
    asset: String,
}

/// A version of an app as it was published.
#[derive(Debug, Eq, PartialEq)]
pub struct Release {
    pub tag: String,
    /// A `.tar.gz`, not unpacked or checked yet.
    pub archive: Vec<u8>,
}

impl Source {
    /// `repository` is such as `owner/name`, and `asset` such as `app.tar.gz`.
    pub fn new(repository: &str, asset: &str) -> Result<Self, String> {
        let (owner, name) = repository
            .split_once('/')
            .filter(|(owner, name)| is_owner(owner) && is_repository(name))
            .ok_or("a repository on GitHub must be written as `owner/name`")?;
        if !is_asset(asset) {
            return Err(
                "the file of a release must have a name such as `app.tar.gz`, of letters, digits, `.`, `_`, `-` and `+`"
                    .to_owned(),
            );
        }
        Ok(Self {
            owner: owner.to_owned(),
            repository: name.to_owned(),
            asset: asset.to_owned(),
        })
    }

    /// As [`Self::new`] takes it.
    pub fn repository(&self) -> String {
        format!("{}/{}", self.owner, self.repository)
    }

    pub fn asset(&self) -> &str {
        &self.asset
    }

    /// The release with the tag `pinned`, or else the one that is marked as the latest.
    pub async fn fetch(&self, pinned: Option<&str>) -> Result<Release, String> {
        let source = self.clone();
        let pinned = pinned.map(str::to_owned);
        let deadline = Instant::now() + LONGEST_FETCH;
        let fetched = spawn_blocking(move || {
            source.fetch_through(&GitHub::new(), pinned.as_deref(), deadline)
        });
        fetched
            .await
            .map_err(|_| "the release could not be fetched".to_owned())?
    }

    fn fetch_through(
        &self,
        transport: &impl Transport,
        pinned: Option<&str>,
        deadline: Instant,
    ) -> Result<Release, String> {
        let requests = Requests {
            transport,
            deadline,
        };
        // The file is then asked for by this tag, so that it is of this release even if a newer one comes meanwhile.
        let found = self.look_up(&requests, pinned)?;
        let archive = self.download(&requests, &found.tag)?;
        if archive.len() as u64 != found.size {
            return Err("the file does not have the size that its release names".to_owned());
        }
        if found.sha256.is_some_and(|sha256| sha256 != hash(&archive)) {
            return Err("the file does not have the SHA-256 that its release names".to_owned());
        }
        Ok(Release {
            tag: found.tag,
            archive,
        })
    }

    fn look_up(
        &self,
        requests: &Requests<'_, impl Transport>,
        pinned: Option<&str>,
    ) -> Result<Found, String> {
        let Self {
            owner, repository, ..
        } = self;
        let which = match pinned {
            Some(tag) if !is_tag(tag) => return Err(UNUSABLE_TAG.to_owned()),
            Some(tag) => format!("tags/{tag}"),
            None => "latest".to_owned(),
        };
        let url = address(&format!(
            "https://{API_HOST}/repos/{owner}/{repository}/releases/{which}"
        ))?;
        let answer = requests.get(&url)?;
        match answer.status {
            200 => {}
            404 => {
                let release = pinned.map_or("release".to_owned(), |tag| format!("release `{tag}`"));
                return Err(format!(
                    "GitHub has no public {release} of `{owner}/{repository}`"
                ));
            }
            301 | 302 | 303 | 307 | 308 => {
                return Err(format!(
                    "`{owner}/{repository}` has another name on GitHub now"
                ));
            }
            status => return Err(unexpected(status)),
        }
        let metadata = read(
            answer.body,
            LARGEST_METADATA,
            "the description of a release",
        )?;
        let release: Value = serde_json::from_slice(&metadata)
            .map_err(|_| "GitHub describes the release with something that is no JSON")?;
        self.find(&release, pinned)
    }

    fn find(&self, release: &Value, pinned: Option<&str>) -> Result<Found, String> {
        let tag = release["tag_name"].as_str().unwrap_or_default();
        if !is_tag(tag) {
            return Err(UNUSABLE_TAG.to_owned());
        }
        if pinned.is_some_and(|pinned| pinned != tag) {
            return Err("GitHub answered with another release than the pinned one".to_owned());
        }
        if release["draft"] == true {
            return Err(format!("the release `{tag}` is not published"));
        }
        let asset = release["assets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|asset| asset["name"] == self.asset.as_str() && asset["state"] == "uploaded")
            .ok_or_else(|| format!("the release `{tag}` has no file `{}`", self.asset))?;
        let size = asset["size"]
            .as_u64()
            .ok_or("GitHub does not tell the size of the file")?;
        if size > LARGEST_ARCHIVE {
            return Err(too_large("the file of a release", LARGEST_ARCHIVE));
        }
        // Files from before GitHub had these are without one.
        let sha256 = match &asset["digest"] {
            Value::Null => None,
            digest => {
                let sha256 = digest
                    .as_str()
                    .and_then(|digest| digest.strip_prefix("sha256:"))
                    .ok_or("GitHub names a digest of the file that is no SHA-256")?;
                Some(sha256.to_ascii_lowercase())
            }
        };
        Ok(Found {
            tag: tag.to_owned(),
            size,
            sha256,
        })
    }

    fn download(
        &self,
        requests: &Requests<'_, impl Transport>,
        tag: &str,
    ) -> Result<Vec<u8>, String> {
        let mut url = address(&format!(
            "https://{HOST}/{}/{}/releases/download/{tag}/{}",
            self.owner, self.repository, self.asset
        ))?;
        for _ in 0..=MOST_REDIRECTS {
            let answer = requests.get(&url)?;
            match answer.status {
                200 => return read(answer.body, LARGEST_ARCHIVE, "the file of a release"),
                301 | 302 | 303 | 307 | 308 => {
                    url = answer
                        .location
                        .and_then(|location| url.join(&location).ok())
                        .filter(|next| self.may_lead_to(next, tag))
                        .ok_or("GitHub leads to a place that no file of a release comes from")?;
                }
                404 => {
                    return Err(format!("the release `{tag}` has no file `{}`", self.asset));
                }
                status => return Err(unexpected(status)),
            }
        }
        Err("GitHub redirects too often".to_owned())
    }

    fn may_lead_to(&self, url: &Url, tag: &str) -> bool {
        // The port is `None` if it is the one of HTTPS.
        let is_plain = url.scheme() == "https"
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none();
        let Some(host) = url.host_str().filter(|_| is_plain) else {
            return false;
        };
        if host != HOST {
            return ASSET_HOSTS.contains(&host);
        }
        // To the same file, with the name of the repository as its owner writes it.
        let file = format!("/releases/download/{tag}/{}", self.asset);
        let repository = format!("/{}/{}", self.owner, self.repository);
        url.path()
            .strip_suffix(&file)
            .is_some_and(|start| start.eq_ignore_ascii_case(&repository))
    }
}

pub const UNUSABLE_TAG: &str = "the tag of a release must start with a letter or a digit, and have only these, `.`, `_`, `-`, `+` and `@`";

/// What GitHub tells about the file before it is there.
struct Found {
    tag: String,
    size: u64,
    /// In lowercase hexadecimal digits.
    sha256: Option<String>,
}

fn is_made_of(text: &str, longest: usize, others: &[u8]) -> bool {
    (1..=longest).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || others.contains(&byte))
}

fn is_owner(text: &str) -> bool {
    is_made_of(text, LONGEST_OWNER, b"-") && !text.starts_with('-')
}

fn is_repository(text: &str) -> bool {
    is_made_of(text, LONGEST_REPOSITORY, b"._-") && text != "." && text != ".."
}

pub fn is_tag(text: &str) -> bool {
    is_made_of(text, LONGEST_TAG, b"._-+@") && text.as_bytes()[0].is_ascii_alphanumeric()
}

fn is_asset(text: &str) -> bool {
    is_made_of(text, LONGEST_ASSET, b"._-+") && !text.starts_with('.') && text.ends_with(".tar.gz")
}

fn address(text: &str) -> Result<Url, String> {
    Url::parse(text).map_err(|_| "the release has no valid address".to_owned())
}

fn unexpected(status: u16) -> String {
    match status {
        403 | 429 => "GitHub takes no more requests from here for now".to_owned(),
        _ => format!("GitHub answered with the status {status}"),
    }
}

fn too_large(what: &str, most: u64) -> String {
    format!("{what} may have {} MiB", most >> 20)
}

fn read(body: impl Read, most: u64, what: &str) -> Result<Vec<u8>, String> {
    let mut content = Vec::new();
    // One more byte shows that it is too large.
    body.take(most + 1)
        .read_to_end(&mut content)
        .map_err(|_| format!("{what} did not arrive completely or in time"))?;
    if content.len() as u64 > most {
        return Err(too_large(what, most));
    }
    Ok(content)
}

/// The SHA-256 in lowercase hexadecimal digits.
pub fn hash(content: &[u8]) -> String {
    let digest = Sha256::digest(content);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

struct Answer {
    status: u16,
    location: Option<String>,
    body: Box<dyn Read>,
}

/// Makes a single request and follows no redirect.
trait Transport {
    /// `within` is also for reading the body.
    fn get(&self, url: &Url, within: Duration) -> Result<Answer, String>;
}

struct Requests<'a, T> {
    transport: &'a T,
    deadline: Instant,
}

impl<T: Transport> Requests<'_, T> {
    fn get(&self, url: &Url) -> Result<Answer, String> {
        let within = self.deadline.saturating_duration_since(Instant::now());
        if within.is_zero() {
            return Err(TOO_SLOW.to_owned());
        }
        self.transport.get(url, within)
    }
}

const TOO_SLOW: &str = "GitHub took too long";

struct GitHub(Agent);

impl GitHub {
    fn new() -> Self {
        // Fails if one is chosen already, which serves as well.
        let _ = aws_lc_rs::default_provider().install_default();
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .https_only(true)
            // Otherwise it takes one from the environment, which can have a password.
            .proxy(None)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .user_agent("neocloud")
            .timeout_connect(Some(Duration::from_secs(30)));
        Self(config.build().into())
    }
}

impl Transport for GitHub {
    fn get(&self, url: &Url, within: Duration) -> Result<Answer, String> {
        let request = self.0.get(url.as_str()).config();
        let response = request.timeout_global(Some(within)).build().call();
        // The text of an error can have the address in it.
        let response = response.map_err(|error| match error {
            ureq::Error::Timeout(_) => TOO_SLOW.to_owned(),
            _ => "cannot connect to GitHub".to_owned(),
        })?;
        let location = response.headers().get("location");
        let location = location.and_then(|location| location.to_str().ok());
        Ok(Answer {
            status: response.status().as_u16(),
            location: location.map(str::to_owned),
            body: Box::new(response.into_body().into_reader()),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::RefCell,
        collections::VecDeque,
        io::{self, Cursor},
    };

    use serde_json::json;

    use super::*;

    const LATEST: &str = "https://api.github.com/repos/flying-dice/shop/releases/latest";
    const PINNED: &str = "https://api.github.com/repos/flying-dice/shop/releases/tags/v1.2.0";
    const FILE: &str = "https://github.com/flying-dice/shop/releases/download/v1.2.0/shop.tar.gz";
    const STORED: &str = "https://release-assets.githubusercontent.com/1/2?sig=secret";
    const SHA256_OF_ABC: &str =
        "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    /// Answers the requests that it expects, in this order.
    #[derive(Default)]
    struct Script(RefCell<VecDeque<(String, Answer)>>);

    impl Script {
        fn answer(self, url: &str, status: u16, body: impl Read + 'static) -> Self {
            self.add(url, status, None, body)
        }

        fn redirect(self, url: &str, location: &str) -> Self {
            self.add(url, 302, Some(location.to_owned()), io::empty())
        }

        fn release(self, url: &str, release: &Value) -> Self {
            self.answer(url, 200, Cursor::new(release.to_string()))
        }

        fn add(
            self,
            url: &str,
            status: u16,
            location: Option<String>,
            body: impl Read + 'static,
        ) -> Self {
            let answer = Answer {
                status,
                location,
                body: Box::new(body),
            };
            self.0.borrow_mut().push_back((url.to_owned(), answer));
            self
        }

        /// Fails unless exactly the expected requests were made.
        fn fetch(self, pinned: Option<&str>) -> Result<Release, String> {
            let deadline = Instant::now() + LONGEST_FETCH;
            let fetched = shop().fetch_through(&self, pinned, deadline);
            assert_eq!(self.0.borrow().len(), 0, "requests are missing");
            if let Err(problem) = &fetched {
                assert!(!problem.contains("://"), "{problem}");
                assert!(!problem.contains("secret"), "{problem}");
            }
            fetched
        }
    }

    impl Transport for Script {
        fn get(&self, url: &Url, within: Duration) -> Result<Answer, String> {
            assert!(within <= LONGEST_FETCH);
            let next = self.0.borrow_mut().pop_front();
            let (expected, answer) = next.expect("one request too many");
            assert_eq!(url.as_str(), expected);
            Ok(answer)
        }
    }

    fn shop() -> Source {
        Source::new("flying-dice/shop", "shop.tar.gz").unwrap()
    }

    /// Its file is `abc`.
    fn release() -> Value {
        json!({
            "tag_name": "v1.2.0",
            "draft": false,
            "assets": [
                { "name": "other.tar.gz", "state": "uploaded", "size": 1, "digest": null },
                {
                    "name": "shop.tar.gz",
                    "state": "uploaded",
                    "size": 3,
                    "digest": SHA256_OF_ABC,
                    "browser_download_url": "https://example.com/shop.tar.gz",
                },
            ],
        })
    }

    fn release_with(key: &str, value: Value) -> Value {
        let mut release = release();
        release["assets"][1][key] = value;
        release
    }

    fn assert_problem(fetched: Result<Release, String>, part: &str) {
        let problem = fetched.expect_err("it was fetched");
        assert!(problem.contains(part), "{problem}");
    }

    #[test]
    fn sources_have_names_that_github_gives() {
        for repository in ["a/b", "flying-dice/neoc2", "A1/my_app.luau", "a/.github"] {
            assert!(
                Source::new(repository, "app.tar.gz").is_ok(),
                "{repository}"
            );
        }
        let long = format!("{}/b", "a".repeat(LONGEST_OWNER + 1));
        for repository in [
            "",
            "a",
            "/",
            "a/",
            "/b",
            "a/b/c",
            "a/..",
            "a/.",
            "-a/b",
            "a.b/c",
            "a/b?c",
            "a/b#c",
            "a/b%2f",
            "a@b/c",
            "a/b\n",
            "a/é",
            "https://github.com/a/b",
            &long,
        ] {
            let problem = Source::new(repository, "app.tar.gz").unwrap_err();
            assert!(problem.contains("`owner/name`"), "{repository}");
        }
    }

    #[test]
    fn assets_are_archives() {
        for asset in ["app.tar.gz", "My-app_1.2+x.tar.gz"] {
            assert!(Source::new("a/b", asset).is_ok(), "{asset}");
        }
        for asset in [
            "",
            ".tar.gz",
            "app.zip",
            "app",
            "../app.tar.gz",
            "a/b.tar.gz",
            "a b.tar.gz",
            "a?b.tar.gz",
            "a%2fb.tar.gz",
            "a\\b.tar.gz",
            "app.tar.gz\r\n",
        ] {
            assert!(Source::new("a/b", asset).is_err(), "{asset}");
        }
    }

    #[test]
    fn the_latest_release_is_fetched_by_its_tag() {
        let script = Script::default()
            .release(LATEST, &release())
            .redirect(FILE, STORED)
            .answer(STORED, 200, &b"abc"[..]);
        let expected = Release {
            tag: "v1.2.0".to_owned(),
            archive: b"abc".to_vec(),
        };
        assert_eq!(script.fetch(None), Ok(expected));
    }

    #[test]
    fn a_pinned_release_is_looked_up_by_its_tag() {
        let script = Script::default()
            .release(PINNED, &release())
            .answer(FILE, 200, &b"abc"[..]);
        assert_eq!(script.fetch(Some("v1.2.0")).unwrap().tag, "v1.2.0");
    }

    #[test]
    fn a_pinned_release_is_no_other() {
        let mut other = release();
        other["tag_name"] = json!("v1.3.0");
        let script = Script::default().release(PINNED, &other);
        assert_problem(script.fetch(Some("v1.2.0")), "another release");
    }

    #[test]
    fn unusable_tags_make_no_request_for_them() {
        for tag in [
            "", ".", "..", "../x", "a/b", "v1?x", "v1#x", "v1%2f", "-v1", "v 1", "v1\n",
        ] {
            assert_problem(Script::default().fetch(Some(tag)), "the tag of a release");
            let mut release = release();
            release["tag_name"] = json!(tag);
            let script = Script::default().release(LATEST, &release);
            assert_problem(script.fetch(None), "the tag of a release");
        }
    }

    #[test]
    fn a_release_needs_the_exact_file() {
        for release in [
            release_with("name", json!("SHOP.tar.gz")),
            release_with("state", json!("starter")),
            json!({ "tag_name": "v1.2.0" }),
        ] {
            let script = Script::default().release(LATEST, &release);
            assert_problem(script.fetch(None), "no file `shop.tar.gz`");
        }
    }

    #[test]
    fn drafts_are_refused() {
        let mut draft = release();
        draft["draft"] = json!(true);
        let script = Script::default().release(LATEST, &draft);
        assert_problem(script.fetch(None), "not published");
    }

    #[test]
    fn metadata_has_a_limit() {
        let script = Script::default().answer(LATEST, 200, io::repeat(b' '));
        assert_problem(script.fetch(None), "may have 2 MiB");
    }

    #[test]
    fn metadata_is_json() {
        let script = Script::default().answer(LATEST, 200, &b"<html>"[..]);
        assert_problem(script.fetch(None), "no JSON");
    }

    #[test]
    fn a_file_that_is_named_as_too_large_is_not_asked_for() {
        let release = release_with("size", json!(LARGEST_ARCHIVE + 1));
        let script = Script::default().release(LATEST, &release);
        assert_problem(script.fetch(None), "may have 8 MiB");
    }

    #[test]
    fn a_file_has_a_limit_whatever_its_release_names() {
        let script = Script::default()
            .release(LATEST, &release())
            .answer(FILE, 200, io::repeat(0));
        assert_problem(script.fetch(None), "may have 8 MiB");
    }

    #[test]
    fn a_file_can_be_as_large_as_the_limit() {
        let mut release = release_with("size", json!(LARGEST_ARCHIVE));
        release["assets"][1]["digest"] = Value::Null;
        let script = Script::default().release(LATEST, &release).answer(
            FILE,
            200,
            io::repeat(0).take(LARGEST_ARCHIVE),
        );
        let fetched = script.fetch(None).unwrap();
        assert_eq!(fetched.archive.len() as u64, LARGEST_ARCHIVE);
    }

    #[test]
    fn a_file_is_the_one_that_its_release_names() {
        for (content, part) in [("ab", "the size"), ("abd", "the SHA-256")] {
            let script =
                Script::default()
                    .release(LATEST, &release())
                    .answer(FILE, 200, content.as_bytes());
            assert_problem(script.fetch(None), part);
        }
        let release = release_with("digest", json!("md5:00"));
        let script = Script::default().release(LATEST, &release);
        assert_problem(script.fetch(None), "no SHA-256");
    }

    #[test]
    fn redirects_lead_to_no_other_place() {
        for location in [
            "https://example.com/shop.tar.gz",
            "https://raw.githubusercontent.com/a?sig=secret",
            "https://github.com.example.com/a",
            "https://release-assets.githubusercontent.com.example.com/a",
            "https://release-assets.githubusercontent.com:8443/a",
            "https://secret@release-assets.githubusercontent.com/a",
            "http://release-assets.githubusercontent.com/a",
            "http://github.com/flying-dice/shop/releases/download/v1.2.0/shop.tar.gz",
            "https://github.com/login",
            "https://github.com/other/shop/releases/download/v1.2.0/shop.tar.gz",
            "https://github.com/flying-dice/shop/releases/download/v1.3.0/shop.tar.gz",
            "https://api.github.com/a",
            "https://127.0.0.1/a",
            "//example.com/a",
            "/login",
            "file:///etc/passwd",
            "https://",
        ] {
            let script = Script::default()
                .release(LATEST, &release())
                .redirect(FILE, location);
            assert_problem(script.fetch(None), "leads to a place");
        }
    }

    #[test]
    fn a_redirect_needs_a_location() {
        let script = Script::default()
            .release(LATEST, &release())
            .answer(FILE, 302, io::empty());
        assert_problem(script.fetch(None), "leads to a place");
    }

    #[test]
    fn each_redirect_is_checked() {
        let script = Script::default()
            .release(LATEST, &release())
            .redirect(FILE, STORED)
            .redirect(STORED, "https://example.com/a");
        assert_problem(script.fetch(None), "leads to a place");
    }

    #[test]
    fn a_redirect_can_correct_the_case_of_the_repository() {
        let path = "/Flying-Dice/Shop/releases/download/v1.2.0/shop.tar.gz";
        let script = Script::default()
            .release(LATEST, &release())
            .redirect(FILE, path)
            .answer(&format!("https://github.com{path}"), 200, &b"abc"[..]);
        assert!(script.fetch(None).is_ok());
    }

    #[test]
    fn redirects_end() {
        let mut script = Script::default()
            .release(LATEST, &release())
            .redirect(FILE, STORED);
        for _ in 0..MOST_REDIRECTS {
            script = script.redirect(STORED, STORED);
        }
        assert_problem(script.fetch(None), "too often");
    }

    #[test]
    fn a_lookup_follows_no_redirect() {
        let script = Script::default().redirect(LATEST, "https://api.github.com/repositories/1");
        assert_problem(script.fetch(None), "another name");
    }

    #[test]
    fn statuses_have_reasons() {
        for (status, part) in [
            (404, "no public release of `flying-dice/shop`"),
            (403, "no more requests"),
            (429, "no more requests"),
            (500, "the status 500"),
        ] {
            let script = Script::default().answer(LATEST, status, io::empty());
            assert_problem(script.fetch(None), part);
        }
        let script = Script::default().answer(PINNED, 404, io::empty());
        assert_problem(script.fetch(Some("v1.2.0")), "release `v1.2.0`");
    }

    #[test]
    fn no_request_starts_after_the_deadline() {
        let fetched = shop().fetch_through(&Script::default(), None, Instant::now());
        assert_problem(fetched, "too long");
    }
}
