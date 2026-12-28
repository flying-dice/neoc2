//! Git repositories that only exist in a test.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use tempfile::TempDir;

/// Runs what `git` asks for on this computer, whatever the server is. So the real `git` of the test speaks to a real one.
const SSH: &str = "sh -c 'for command; do :; done; eval \"exec $command\"' ssh";

#[derive(Debug)]
pub struct Repositories(TempDir);

impl Repositories {
    pub fn new() -> Self {
        Self(TempDir::new().unwrap())
    }

    pub fn folder(&self) -> &Path {
        self.0.path()
    }

    /// So that this computer answers for every server.
    pub fn answer_ssh(command: &mut Command) {
        command.env("GIT_SSH_COMMAND", SSH);
    }

    /// Replaces the files on the branch `main` by these and gives them a tag. Returns the files of the repository, as a server without a program for Git has them.
    pub fn commit(
        &self,
        name: &str,
        tag: &str,
        files: &[(String, String)],
    ) -> Vec<(String, Vec<u8>)> {
        let repository = self.0.path().join(format!("{name}.git"));
        let git = |arguments: &[&str], work: &Path| run(&repository, work, arguments);
        let work = TempDir::new().unwrap();
        if !repository.exists() {
            fs::create_dir_all(&repository).unwrap();
            git(&["init", "--quiet", "--initial-branch=main"], work.path());
        }
        for (path, content) in files {
            fs::write(work.path().join(path), content).unwrap();
        }
        git(&["add", "--all"], work.path());
        git(&["commit", "--quiet", "--message", tag], work.path());
        git(&["tag", tag], work.path());
        git(&["update-server-info"], work.path());
        let paths = files_in(&repository);
        let files = paths.into_iter().map(|path| {
            let place = path.strip_prefix(self.0.path()).unwrap();
            (format!("/{}", place.display()), fs::read(&path).unwrap())
        });
        files.collect()
    }
}

fn run(repository: &Path, work: &Path, arguments: &[&str]) {
    let mut command = Command::new("git");
    command.arg("--git-dir").arg(repository);
    command.arg("--work-tree").arg(work);
    for setting in [
        "user.name=test",
        "user.email=test@example.com",
        "commit.gpgSign=false",
        "tag.gpgSign=false",
    ] {
        command.args(["-c", setting]);
    }
    assert!(command.args(arguments).status().unwrap().success());
}

fn files_in(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(files_in(&path));
        } else {
            files.push(path);
        }
    }
    files
}
