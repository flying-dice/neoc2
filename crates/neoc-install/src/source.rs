//! Where a package comes from, as `loom.config.luau` and `neoc.lock` name it. The texts are those of Bun, except for releases.

use std::{fmt, str::FromStr};

use crate::{
    Error,
    github::GITHUB,
    names,
    release::{Release, ReleaseLine, Repository},
};

const GITHUB_PREFIX: &str = "github:";
const FILE_PREFIX: &str = "file:";
const ARCHIVE_ENDINGS: [&str; 2] = [".tgz", ".tar.gz"];

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// Of a public repository on GitHub, as `example/pears@v1.2.0`. Only of these neoc knows which one is newer.
    Release(Release),
    Git(Git),
    /// The address of a `.tar.gz`.
    Web(String),
    /// The path of a `.tar.gz`, from the project or absolute, with `/` on every system. One on a Windows network share starts with
    /// `//server/share`.
    File(String),
    /// The path of a folder. Whoever works on what is in there changes it all the time, so nothing about its content is locked.
    Folder(String),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Git {
    /// As it is written, such as `git+ssh://git@example.com/pears.git`.
    pub repository: String,
    /// A tag, a branch or a commit. Without one, it is the branch that the repository starts with.
    pub revision: Option<String>,
}

/// The sources that can stand in for each other.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Line {
    Release(ReleaseLine),
    Exact(Source),
}

impl Git {
    /// What the program `git` takes. `github` is the address of GitHub.
    pub fn address(&self, github: &str) -> String {
        if let Some(repository) = self.repository.strip_prefix(GITHUB_PREFIX) {
            return format!("{github}/{repository}.git");
        }
        let address = self.repository.strip_prefix("git+");
        address.unwrap_or(&self.repository).to_owned()
    }
}

impl Source {
    pub fn release(&self) -> Option<&Release> {
        match self {
            Self::Release(release) => Some(release),
            _ => None,
        }
    }

    /// The repository on GitHub, whichever way it is written.
    pub fn repository_on_github(&self) -> Option<Repository> {
        let git = match self {
            Self::Release(release) => return Some(release.repository.clone()),
            Self::Git(git) => git,
            _ => return None,
        };
        if let Some(repository) = git.repository.strip_prefix(GITHUB_PREFIX) {
            return repository.parse().ok();
        }
        let address = without_query(&git.repository);
        let (server, path) = match address.split_once("://") {
            Some((_scheme, rest)) => {
                let (server, path) = rest.split_once('/')?;
                let without_port = server.split_once(':').map(|(server, _port)| server);
                (without_port.unwrap_or(server), path)
            }
            // The short form for `ssh`, which has no port.
            None => address.split_once(':')?,
        };
        let server = server.rsplit_once('@').map_or(server, |(_, server)| server);
        let is_github = server.eq_ignore_ascii_case("github.com");
        let repository = is_github.then(|| path.trim_matches('/').parse())?;
        repository.ok()
    }

    /// For the form of Lute: the repository, as `example/pears`, and the tag, branch or commit.
    pub fn on_github(&self) -> Option<(String, Option<String>)> {
        match self {
            Self::Release(release) => Some((release.repository.to_string(), Some(release.tag()))),
            Self::Git(git) => {
                let repository = git.repository.strip_prefix(GITHUB_PREFIX)?;
                Some((repository.to_owned(), git.revision.clone()))
            }
            _ => None,
        }
    }

    pub fn line(&self) -> Line {
        match self {
            Self::Release(release) => Line::Release(release.release_line()),
            other => Line::Exact(other.clone()),
        }
    }

    pub fn is_older_than(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Release(one), Self::Release(other)) => one.version < other.version,
            _ => false,
        }
    }

    /// Whether something else can be there tomorrow. A release never changes.
    pub fn can_change(&self) -> bool {
        !matches!(self, Self::Release(_))
    }

    /// Whether these are versions of one package.
    pub fn is_same_package(&self, other: &Self) -> bool {
        match (self.repository_on_github(), other.repository_on_github()) {
            (Some(one), Some(other)) => one == other,
            _ => match (self, other) {
                (Self::Git(one), Self::Git(other)) => one.repository == other.repository,
                _ => self == other,
            },
        }
    }

    /// For the folder with its files, and for a package that does not say how it is called.
    pub fn name(&self) -> String {
        let path = match self {
            Self::Release(release) => return release.repository.name().to_owned(),
            Self::Git(git) => without_query(&git.repository),
            Self::Web(address) => without_query(address),
            Self::File(path) | Self::Folder(path) => path,
        };
        let last = path.rsplit(['/', ':']).find(|part| !part.is_empty());
        let last = last.unwrap_or_default().to_ascii_lowercase();
        let endings = [".git"].into_iter().chain(ARCHIVE_ENDINGS);
        let name = endings
            .filter_map(|ending| last.strip_suffix(ending))
            .next()
            .unwrap_or(&last);
        let can_be_name = names::is_valid(name)
            && names::is_portable(name)
            && names::is_portable(&format!("{name}@{}", "0".repeat(neoc_packages::ID_LENGTH)))
            && neoc_packages::can_be_package(name);
        if can_be_name { name } else { "package" }.to_owned()
    }

    /// The same source, as the project would name it. `self` is how the package from `parent` names it.
    pub fn seen_from_project(self, parent: &Self) -> Result<Self, Error> {
        let (Self::File(path) | Self::Folder(path)) = &self else {
            return Ok(self);
        };
        let Self::Folder(folder) = parent else {
            return Err(format!(
                "it uses `{self}`, but only a package that is a folder itself can use what is on this computer"
            ));
        };
        Ok(self.with_path(join(folder, path)))
    }

    /// The same source for a path that starts in `folder`.
    pub fn seen_from(self, folder: &str) -> Self {
        match &self {
            Self::File(path) | Self::Folder(path) => self.with_path(join(folder, path)),
            _ => self,
        }
    }

    fn with_path(&self, path: String) -> Self {
        match self {
            Self::File(_) => Self::File(path),
            _ => Self::Folder(path),
        }
    }

    /// For files. What `Display` shows can lack a part.
    pub fn text(&self) -> String {
        match self {
            Self::Web(address) => address.clone(),
            Self::Git(git) => match &git.revision {
                Some(revision) => format!("{}#{revision}", git.repository),
                None => git.repository.clone(),
            },
            other => other.to_string(),
        }
    }
}

/// For people. An address can have a token behind its `?`, so that is left out.
impl fmt::Display for Source {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Release(release) => release.fmt(formatter),
            Self::Git(Git {
                repository,
                revision,
            }) => {
                formatter.write_str(without_query(repository))?;
                match revision {
                    Some(revision) => write!(formatter, "#{revision}"),
                    None => Ok(()),
                }
            }
            Self::Web(address) => formatter.write_str(without_query(address)),
            Self::File(path) | Self::Folder(path) => {
                // The `//` of `file://` is taken off when it is read, so a share needs it in front of its own, as in RFC 8089.
                let before_share = if path.starts_with("//") { "//" } else { "" };
                write!(formatter, "{FILE_PREFIX}{before_share}{path}")
            }
        }
    }
}

impl FromStr for Source {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        // They would need quotes in the files that name the source, and no address has them.
        if text.contains(|letter: char| letter.is_control() || "\"\\`".contains(letter)) {
            return Err(
                "a source of a package cannot have a `\\`, a quote or a control character"
                    .to_owned(),
            );
        }
        if let Some(path) = text.strip_prefix(FILE_PREFIX) {
            return Ok(on_this_computer(path.strip_prefix("//").unwrap_or(path)));
        }
        if is_path(text) {
            return Ok(on_this_computer(text));
        }
        let (address, revision) = match text.split_once('#') {
            Some((address, revision)) => (address, Some(revision)),
            None => (text, None),
        };
        if let Some(repository) = address.strip_prefix(GITHUB_PREFIX) {
            return on_github(repository.parse()?, revision);
        }
        let page = address.strip_prefix(GITHUB);
        if let Some(page) = page.and_then(|page| page.strip_prefix('/'))
            && let Ok(repository) = page.trim_end_matches('/').parse()
        {
            return on_github(repository, revision);
        }
        if is_git(address) {
            check_no_secret(address)?;
            return Ok(Self::Git(Git {
                repository: address.to_owned(),
                revision: revision.map(checked_revision).transpose()?,
            }));
        }
        if is_web(address) {
            check_no_secret(address)?;
            if revision.is_some() {
                return Err(format!(
                    "`{}` is an archive, so it cannot have a `#`. For a Git repository, write `git+` in front",
                    without_query(address)
                ));
            }
            return Ok(Self::Web(address.to_owned()));
        }
        if text.contains(':') {
            return Err(format!(
                "neoc does not know the source `{}`. It takes a repository on GitHub such as `example/pears`, a path, an address, or a Git repository, and no registry yet",
                without_query(text)
            ));
        }
        text.parse().map(Self::Release)
    }
}

/// A tag such as `v1.2.0` is a release. neoc gets the others with Git, also `1.2.0`: that is another tag, for Lute too.
pub fn on_github(repository: Repository, revision: Option<&str>) -> Result<Source, Error> {
    let version = revision.filter(|revision| revision.starts_with('v'));
    let version = version.and_then(|tag| crate::release::parse_version(tag).ok());
    if let Some(version) = version {
        return Ok(Source::Release(Release {
            repository,
            version,
        }));
    }
    Ok(Source::Git(Git {
        repository: format!("{GITHUB_PREFIX}{repository}"),
        revision: revision.map(checked_revision).transpose()?,
    }))
}

fn on_this_computer(path: &str) -> Source {
    let path = join("", path);
    if is_archive(&path) {
        Source::File(path)
    } else {
        Source::Folder(path)
    }
}

/// Whether a file with this name or path is a `.tar.gz`.
pub fn is_archive(path: &str) -> bool {
    let lower_case = path.to_ascii_lowercase();
    let mut endings = ARCHIVE_ENDINGS.iter();
    endings.any(|ending| lower_case.ends_with(ending))
}

fn is_path(text: &str) -> bool {
    let first = text.split('/').next();
    first == Some(".") || first == Some("..") || is_absolute(text)
}

/// Also with the name of a drive on Windows, as in `C:/pears`.
fn is_absolute(path: &str) -> bool {
    path.starts_with('/') || std::path::Path::new(path).is_absolute()
}

/// Whether this starts as `//server/share`, a Windows network share.
fn is_on_share(path: &str) -> bool {
    let server = path
        .strip_prefix("//")
        .and_then(|rest| rest.split('/').next());
    server.is_some_and(|server| !["", ".", ".."].contains(&server))
}

/// Works on the texts only, so that everyone gets the same one. So a `..` after a link leads out of the folder with the link, as in
/// `require` and in what `cd` does.
fn join(folder: &str, path: &str) -> String {
    let (base, whole) = if is_absolute(path) {
        (path, path.to_owned())
    } else {
        (folder, format!("{folder}/{path}"))
    };
    // A `..` does not take away the server or the share.
    let (root, kept) = if is_on_share(base) {
        ("//", 2)
    } else if base.starts_with('/') {
        ("/", 0)
    } else {
        ("", 0)
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in whole.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.len() > kept && parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            ".." if !root.is_empty() => {}
            _ => parts.push(part),
        }
    }
    match format!("{root}{}", parts.join("/")) {
        empty if empty.is_empty() => ".".to_owned(),
        path => path,
    }
}

fn is_web(address: &str) -> bool {
    ["https://", "http://"]
        .iter()
        .any(|scheme| address.starts_with(scheme))
}

fn is_git(address: &str) -> bool {
    let is_repository = is_web(address) && address.ends_with(".git");
    let has_scheme = ["git+https://", "git+http://", "git+ssh://", "ssh://"]
        .iter()
        .any(|scheme| address.starts_with(scheme));
    // As `git@example.com:pears.git`, which `ssh` and `git clone` take.
    let short = address.split_once(':').is_some_and(|(server, path)| {
        server.contains('@') && !server.contains('/') && !path.starts_with("//")
    });
    is_repository || has_scheme || short
}

/// These files are in version control. The name of a user is needed for `ssh`, and says nothing.
fn check_no_secret(address: &str) -> Result<(), Error> {
    let rest = address
        .split_once("://")
        .map_or(address, |(_scheme, rest)| rest);
    let server = rest.split('/').next().unwrap_or_default();
    let user = server.rsplit_once('@').map(|(user, _)| user);
    if address.contains(char::is_whitespace) {
        return Err("the address of a package cannot have a space".to_owned());
    }
    if server.starts_with('-') || server.is_empty() {
        return Err("the address of a package names no server".to_owned());
    }
    let is_ssh = !is_web(address.strip_prefix("git+").unwrap_or(address));
    if user.is_some_and(|user| !is_ssh || user.contains(':')) {
        return Err(
            "the address of a package cannot have a password or a user in it, because everyone could read that in the project. Let Git keep it, and use the address without it"
                .to_owned(),
        );
    }
    Ok(())
}

/// By the rules that Git has for the names of tags and branches.
fn checked_revision(revision: &str) -> Result<String, Error> {
    let is_refused = |letter: char| letter.is_whitespace() || "~^:?*[#".contains(letter);
    if revision.is_empty()
        || revision.starts_with('-')
        || revision.contains(is_refused)
        || revision.contains("..")
        || revision.contains("@{")
    {
        return Err(format!(
            "`{revision}` is not the name of a tag, a branch or a commit"
        ));
    }
    Ok(revision.to_owned())
}

fn without_query(address: &str) -> &str {
    address.split('?').next().unwrap_or(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Source {
        text.parse()
            .unwrap_or_else(|error| panic!("{text}: {error}"))
    }

    #[test]
    fn what_bun_takes_is_a_source() {
        for (text, address, name) in [
            (
                "git+https://github.com/iamkun/dayjs.git",
                "https://github.com/iamkun/dayjs.git",
                "dayjs",
            ),
            (
                "git+ssh://github.com/lodash/lodash.git#4.17.21",
                "ssh://github.com/lodash/lodash.git",
                "lodash",
            ),
            (
                "git@github.com:moment/moment.git",
                "git@github.com:moment/moment.git",
                "moment",
            ),
            (
                "github:colinhacks/zod",
                "https://github.com/colinhacks/zod.git",
                "zod",
            ),
            (
                "https://example.com/Pears.git#main",
                "https://example.com/Pears.git",
                "pears",
            ),
        ] {
            let source = parse(text);
            let Source::Git(git) = &source else {
                panic!("{text}: {source:?}");
            };
            assert_eq!(git.address(GITHUB), address);
            assert_eq!(source.name(), name);
            assert_eq!(source.text(), text);
            assert_eq!(parse(&source.text()), source);
        }
        let archive = parse("https://registry.npmjs.org/react/-/react-18.2.0.tgz");
        assert!(matches!(archive, Source::Web(_)));
        assert_eq!(archive.name(), "react-18.2.0");
    }

    #[test]
    fn a_version_on_github_is_a_release() {
        for text in [
            "example/pears@v1.2.0",
            "github:example/pears#v1.2.0",
            "https://github.com/Example/Pears#v1.2.0",
        ] {
            assert_eq!(parse(text).text(), "example/pears@v1.2.0", "{text}");
        }
        for text in ["github:example/pears", "https://github.com/example/pears/"] {
            assert_eq!(parse(text).text(), "github:example/pears", "{text}");
        }
        for address in [
            "github:example/pears",
            "git+https://github.com/Example/pears.git#main",
            "git+ssh://git@github.com/example/pears",
            "git+https://github.com:443/example/pears.git",
            "ssh://git@github.com:22/example/pears.git",
            "git@github.com:example/pears.git",
        ] {
            for other in ["example/pears@v1.2.0", "github:example/pears#main"] {
                assert!(parse(other).is_same_package(&parse(address)), "{address}");
            }
        }
        let elsewhere = parse("git@example.com:example/pears.git");
        assert_eq!(elsewhere.repository_on_github(), None);
        // As for Lute, the tag is exactly this.
        assert_eq!(
            parse("github:example/pears#1.2.0").text(),
            "github:example/pears#1.2.0"
        );
    }

    #[test]
    fn a_path_leads_from_the_project() {
        assert_eq!(parse("./libs//pears/").text(), "file:libs/pears");
        assert_eq!(
            parse("file:../a/../pears.tgz"),
            Source::File("../pears.tgz".to_owned())
        );
        assert_eq!(parse("/a/../../pears").text(), "file:/pears");
        assert_eq!(parse(".").text(), "file:.");
        let used = |parent: &str, text: &str| parse(text).seen_from_project(&parse(parent));
        assert_eq!(
            used("../pears", "../plums").unwrap().text(),
            "file:../plums"
        );
        assert_eq!(
            used("/x/pears", "../plums").unwrap().text(),
            "file:/x/plums"
        );
        assert_eq!(used("../pears", "/plums").unwrap().text(), "file:/plums");
        for elsewhere in [
            "a/pears@v1.0.0",
            "https://example.com/pears.tgz",
            "../pears.tgz",
        ] {
            assert!(used(elsewhere, "../plums").is_err(), "{elsewhere}");
        }
        assert_eq!(
            parse("../plums.tgz").seen_from("shop/src").text(),
            "file:shop/plums.tgz"
        );
    }

    #[test]
    fn a_path_on_a_share_keeps_its_two_slashes() {
        for (text, path) in [
            ("//server/share/pears", "//server/share/pears"),
            ("file:////server/share/pears", "//server/share/pears"),
            ("//server//share/./a/../pears/", "//server/share/pears"),
            ("//server/share/../../pears", "//server/share/pears"),
            ("//server/share/..", "//server/share"),
            ("//server/..", "//server"),
            ("//server", "//server"),
        ] {
            let source = parse(text);
            assert_eq!(source, Source::Folder(path.to_owned()), "{text}");
            assert_eq!(source.text(), format!("file://{path}"), "{text}");
            assert_eq!(parse(&source.text()), source, "{text}");
        }
        assert_eq!(
            parse("//server/share/pears.tgz"),
            Source::File("//server/share/pears.tgz".to_owned())
        );
        for (text, path) in [
            ("///server/share", "/server/share"),
            ("////server/share", "/server/share"),
            ("//./pears", "/pears"),
            ("//../pears", "/pears"),
            ("file://libs/pears", "libs/pears"),
            ("file:///pears", "/pears"),
        ] {
            assert_eq!(parse(text), Source::Folder(path.to_owned()), "{text}");
        }
        let used = |text: &str| {
            let parent = parse("//server/share/pears");
            parse(text).seen_from_project(&parent).unwrap().text()
        };
        assert_eq!(used("../plums"), "file:////server/share/plums");
        assert_eq!(used("../../../plums"), "file:////server/share/plums");
        assert_eq!(used("/plums"), "file:/plums");
        assert_eq!(
            parse("//server/share/pears").seen_from("libs").text(),
            "file:////server/share/pears"
        );
    }

    #[test]
    fn a_secret_is_refused_and_not_shown() {
        for text in [
            "https://user:secret@example.com/pears.tgz",
            "https://secret@example.com/pears.git",
            "git+https://secret@example.com/pears",
            "git+ssh://git:secret@example.com/pears",
        ] {
            let error = text.parse::<Source>().unwrap_err();
            assert!(!error.contains("secret"), "{error}");
        }
        for (text, shown) in [
            (
                "https://example.com/pears.tgz?token=secret",
                "https://example.com/pears.tgz",
            ),
            (
                "git+https://example.com/pears.git?token=secret#main",
                "git+https://example.com/pears.git#main",
            ),
        ] {
            let source = parse(text);
            assert_eq!(source.to_string(), shown);
            assert_eq!(source.text(), text);
            assert_eq!(source.name(), "pears");
        }
    }

    #[test]
    fn nothing_becomes_an_option_of_git() {
        for text in [
            "git+https://example.com/pears.git#--upload-pack=x",
            "git+ssh://-oProxyCommand=x/pears.git",
            "-x@example.com:pears.git",
            "git+https://example.com/pears.git#a b",
            "git+https://example.com/pears.git#",
            "git+ext::sh",
            "git+file:///pears",
            "../pears\"",
        ] {
            assert!(text.parse::<Source>().is_err(), "{text}");
        }
    }

    #[test]
    fn a_name_that_no_folder_can_have_is_replaced() {
        for text in [
            "git+https://example.com/.git",
            "../aux",
            "../my pears",
            "..",
        ] {
            assert_eq!(parse(text).name(), "package", "{text}");
        }
    }
}
