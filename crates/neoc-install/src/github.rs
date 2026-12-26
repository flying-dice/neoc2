use std::{env, ffi::OsString, time::Duration};

use rustls::crypto::aws_lc_rs;
use semver::Version;
use ureq::{
    Agent, Body, ResponseExt,
    http::Response,
    tls::{RootCerts, TlsConfig},
};

use crate::{
    Error,
    release::{Release, Repository, parse_version},
};

pub const GITHUB: &str = "https://github.com";
/// Where packages come from instead of that, such as a mirror inside a company.
const MIRROR: &str = "NEOC_GITHUB_URL";
/// In bytes, for one download.
const LARGEST_DOWNLOAD: u64 = 1 << 28;

/// The public pages of GitHub. Unlike its API, they need no account and have no low limit for each hour.
pub struct GitHub {
    agent: Agent,
    url: String,
}

impl GitHub {
    pub fn new() -> Result<Self, Error> {
        // Fails if one is chosen already, which serves as well.
        let _ = aws_lc_rs::default_provider().install_default();
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .user_agent("neoc")
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_global(Some(Duration::from_secs(600)));
        let mirror = env::var_os(MIRROR).filter(|url| !url.is_empty());
        let mirror = mirror.map(OsString::into_string).transpose();
        let mirror = mirror.map_err(|_| format!("{MIRROR} is not a text in UTF-8"))?;
        let url = mirror.unwrap_or_else(|| GITHUB.to_owned());
        Ok(Self {
            agent: config.build().into(),
            url: url.trim_end_matches('/').to_owned(),
        })
    }

    /// The release that its author has marked as the latest. An author who takes a bad one back marks another.
    pub fn latest(&self, repository: &Repository) -> Result<Version, Error> {
        let path = format!("{repository}/releases/latest");
        let response = self.get(&path)?.ok_or_else(|| {
            let server = self.server();
            format!("{server} has no public repository `{repository}` with a release")
        })?;
        // GitHub leads to `releases/tag/v1.2.0`, or without a release to `releases`. A tag can have a `/` too, and is all that
        // follows.
        let (_, tag) = response
            .get_uri()
            .path()
            .split_once("/releases/tag/")
            .ok_or_else(|| format!("`{repository}` has no release"))?;
        if !tag.starts_with('v') {
            return Err(format!(
                "the latest release of `{repository}` is `{tag}`, but a version must be a tag such as `v1.2.0`"
            ));
        }
        parse_version(tag).map_err(|error| format!("the latest release of `{repository}`: {error}"))
    }

    /// The files of a version, as `.tar.gz`.
    pub fn archive(&self, release: &Release) -> Result<Vec<u8>, Error> {
        self.download(&format!(
            "{}/archive/refs/tags/{}.tar.gz",
            release.repository,
            release.tag()
        ))?
        .ok_or_else(|| {
            format!(
                "{} has no public `{release}`, with a tag `{}`",
                self.server(),
                release.tag()
            )
        })
    }

    /// A file that was added to the release.
    pub fn asset(&self, release: &Release, name: &str) -> Result<Vec<u8>, Error> {
        self.download(&format!(
            "{}/releases/download/{}/{name}",
            release.repository,
            release.tag()
        ))?
        .ok_or_else(|| format!("the release `{release}` has no file `{name}`"))
    }

    fn download(&self, path: &str) -> Result<Option<Vec<u8>>, Error> {
        let Some(response) = self.get(path)? else {
            return Ok(None);
        };
        let mut body = response.into_body();
        let content = body.with_config().limit(LARGEST_DOWNLOAD).read_to_vec();
        content.map(Some).map_err(|error| self.failed(path, &error))
    }

    /// `None` if nothing is there.
    fn get(&self, path: &str) -> Result<Option<Response<Body>>, Error> {
        let response = self.agent.get(format!("{}/{path}", self.url)).call();
        let response = response.map_err(|error| self.failed(path, &error))?;
        match response.status().as_u16() {
            200 => Ok(Some(response)),
            404 => Ok(None),
            status => Err(self.failed(path, &format!("status {status}"))),
        }
    }

    fn failed(&self, path: &str, reason: &dyn std::fmt::Display) -> Error {
        format!("cannot get {path} from {}: {reason}", self.server())
    }

    /// For errors. The address of a mirror can have a password in it.
    fn server(&self) -> String {
        if self.url == GITHUB {
            "GitHub".to_owned()
        } else {
            format!("the server in {MIRROR}")
        }
    }
}
