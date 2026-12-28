//! Gets packages with the program `git`, so that it finds the keys and passwords that the user has given it or `ssh`. neoc never sees them.

use std::{
    io::{self, ErrorKind, Read},
    path::Path,
    process::{Command, Stdio},
};

use flate2::{Compression, read::GzEncoder};
use tempfile::TempDir;

use crate::{Error, archive::LARGEST_ARCHIVE};

/// Would lead `git` to another repository, as when a hook of Git runs neoc.
const OF_ANOTHER_REPOSITORY: [&str; 6] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
];

/// The files must be the same on every computer, whatever its user has set.
const SAME_FILES: [&str; 7] = [
    "core.autocrlf=false",
    "core.eol=lf",
    // Without the attributes of the user. Those in the repository count.
    "core.attributesFile=",
    // Of files in Git LFS, a package has the pointers, as in the archives of GitHub.
    "filter.lfs.smudge=",
    "filter.lfs.process=",
    "filter.lfs.required=false",
    "tar.umask=0022",
];

/// Where the branch goes that a repository starts with, which has no name of its own here.
const START: &str = "refs/neoc/start";

/// A commit, and its files as a `.tar.gz` with one folder around them.
pub struct Checkout {
    pub commit: String,
    pub archive: Vec<u8>,
}

/// `revision` is a tag, a branch or a commit, or `None` for the start of the repository.
///
/// Limit: a repository is downloaded however large it is.
pub fn check_out(address: &str, revision: Option<&str>) -> Result<Checkout, Error> {
    let folder = TempDir::new().map_err(|error| format!("a temporary folder: {error}"))?;
    let git = Git(folder.path());
    // Without the files that a user wants in each new repository.
    git.run(&["init", "--quiet", "--bare", "--template="])?;
    let revision = revision.filter(|revision| *revision != "HEAD");
    let commit = match git.fetch_only(address, revision.unwrap_or("HEAD")) {
        Ok(commit) => commit,
        // Some servers do not give a single commit away, and none finds one by the start of its name.
        Err(_) => git.fetch_all(address, revision)?,
    };
    let archive = git.archive(&commit)?;
    Ok(Checkout { commit, archive })
}

/// With the folder of a repository.
struct Git<'a>(&'a Path);

impl Git<'_> {
    fn fetch_only(&self, address: &str, revision: &str) -> Result<String, Error> {
        self.run(&[
            "fetch",
            "--quiet",
            "--depth=1",
            "--no-tags",
            address,
            revision,
        ])?;
        self.commit("FETCH_HEAD")
    }

    fn fetch_all(&self, address: &str, revision: Option<&str>) -> Result<String, Error> {
        let start = format!("+HEAD:{START}");
        let mut arguments = vec!["fetch", "--quiet", "--no-tags", address];
        match revision {
            Some(_) => arguments.extend(["+refs/tags/*:refs/tags/*", "+refs/heads/*:refs/heads/*"]),
            None => arguments.push(&start),
        }
        self.run(&arguments)?;
        let revision = revision.unwrap_or(START);
        self.commit(revision)
            .map_err(|_| format!("it has no tag, branch or commit `{revision}`"))
    }

    fn commit(&self, revision: &str) -> Result<String, Error> {
        let revision = format!("{revision}^{{commit}}");
        let commit = self.run(&["rev-parse", "--verify", "--quiet", &revision])?;
        Ok(commit.trim().to_owned())
    }

    fn archive(&self, commit: &str) -> Result<Vec<u8>, Error> {
        // Of a commit, Git would write into files with `export-subst` what it knows here about branches and tags. A tree has none.
        let tree = format!("{commit}^{{tree}}");
        let mut command = self.command(&["archive", "--format=tar", "--prefix=package/", &tree]);
        let mut program = command
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(cannot_start)?;
        let output = program.stdout.take().expect("it is piped");
        let mut archive = Vec::new();
        // Whoever unpacks this refuses one that is too large, and Git ends when nobody reads the rest.
        let read = GzEncoder::new(output.take(LARGEST_ARCHIVE + 1), Compression::fast())
            .read_to_end(&mut archive);
        let ended = program.wait();
        let is_whole = ended.is_ok_and(|status| status.success());
        match read {
            Ok(_) if is_whole => Ok(archive),
            Ok(_) => Err("Git cannot give its files away, or they are too large".to_owned()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Returns what it prints.
    fn run(&self, arguments: &[&str]) -> Result<String, Error> {
        let output = self.command(arguments).output().map_err(cannot_start)?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        Err(without_secrets(&String::from_utf8_lossy(&output.stderr)))
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new("git");
        command.arg("--git-dir").arg(self.0);
        for setting in SAME_FILES {
            command.args(["-c", setting]);
        }
        for variable in OF_ANOTHER_REPOSITORY {
            command.env_remove(variable);
        }
        // Without this it could wait for a password that nobody types, as in CI. `ssh` asks as the user has set it.
        command.env("GIT_TERMINAL_PROMPT", "0");
        command.env("GIT_ATTR_NOSYSTEM", "1").args(arguments);
        command
    }
}

#[expect(clippy::needless_pass_by_value, reason = "for `map_err`")]
fn cannot_start(error: io::Error) -> Error {
    if error.kind() == ErrorKind::NotFound {
        "neoc needs the program `git` for this, and does not find it".to_owned()
    } else {
        format!("the program `git`: {error}")
    }
}

/// A line of what Git says. An address can have a password in it, from the settings of a user or behind a `?`.
fn without_secrets(message: &str) -> Error {
    let words = message.split_whitespace().map(|word| {
        let Some((scheme, rest)) = word.split_once("://") else {
            return word.to_owned();
        };
        let end = rest.find('/').unwrap_or(rest.len());
        let (server, path) = rest.split_at(end);
        let server = server.rsplit_once('@').map_or(server, |(_, server)| server);
        let path = match path.split_once('?') {
            // Git writes a quote around an address.
            Some((path, query)) if query.contains('\'') => format!("{path}'"),
            Some((path, _)) => path.to_owned(),
            None => path.to_owned(),
        };
        format!("{scheme}://{server}{path}")
    });
    words.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_left_out() {
        assert_eq!(
            without_secrets(
                "fatal: unable to access 'https://me:secret@example.com/pears.git?token=secret/':\nno"
            ),
            "fatal: unable to access 'https://example.com/pears.git' no"
        );
    }
}
