use std::{env, ffi::OsString};

use semver::Version;
use ureq::{Body, ResponseExt, http::Response};

use crate::{
    Error,
    release::{Release, Repository, parse_version},
    web::Web,
};

pub const GITHUB: &str = "https://github.com";
/// The same server, as `gh` takes it in front of a repository.
pub const GITHUB_HOST: &str = "github.com";
/// Where packages come from instead of that, such as a mirror inside a company.
const MIRROR: &str = "NEOC_GITHUB_URL";

/// The public pages of GitHub. Unlike its API, they need no account and have no low limit for each hour.
pub struct GitHub<'a> {
    web: &'a Web,
    url: String,
}

impl<'a> GitHub<'a> {
    pub fn new(web: &'a Web) -> Result<Self, Error> {
        let mirror = env::var_os(MIRROR).filter(|url| !url.is_empty());
        let mirror = mirror.map(OsString::into_string).transpose();
        let mirror = mirror.map_err(|_| format!("{MIRROR} is not a text in UTF-8"))?;
        let url = mirror.unwrap_or_else(|| GITHUB.to_owned());
        Ok(Self {
            web,
            url: url.trim_end_matches('/').to_owned(),
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// GitHub itself, whatever mirror is set for downloads.
    pub fn public(web: &'a Web) -> Self {
        Self {
            web,
            url: GITHUB.to_owned(),
        }
    }

    #[cfg(test)]
    pub fn at(web: &'a Web, url: &str) -> Self {
        Self {
            web,
            url: url.to_owned(),
        }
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
        let content = self.web.download(&self.address(path));
        content.map_err(|error| self.failed(path, &error))
    }

    /// `None` if nothing is there.
    fn get(&self, path: &str) -> Result<Option<Response<Body>>, Error> {
        let response = self.web.get(&self.address(path));
        response.map_err(|error| self.failed(path, &error))
    }

    fn address(&self, path: &str) -> String {
        format!("{}/{path}", self.url)
    }

    fn failed(&self, path: &str, reason: &str) -> Error {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_are_made_where_the_tag_is_read() {
        let web = Web::new();
        let github = GitHub::public(&web);
        assert_eq!(github.url(), format!("https://{GITHUB_HOST}"));
    }
}
