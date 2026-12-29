//! A PostgreSQL of its own, that ends with this.

use std::{
    env, fs,
    os::unix::{
        fs::{MetadataExt, chown},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use sqlx::postgres::PgConnectOptions;
use tempfile::TempDir;

/// Only part of the name of the socket.
const PORT: u16 = 5432;
pub const PASSWORD: &str = "only for tests";

#[derive(Debug)]
pub struct Server {
    /// Has the data, and the socket, so that no port is needed.
    folder: TempDir,
    /// The user and group that it runs as, if not as those of the tests.
    ids: Option<(u32, u32)>,
}

impl Server {
    pub fn start() -> Self {
        let folder = TempDir::new().unwrap();
        // PostgreSQL refuses to run as root, and its packages bring a user for it.
        let is_root = folder.path().metadata().unwrap().uid() == 0;
        let ids = is_root.then(ids_of_postgres);
        if let Some((user, group)) = ids {
            chown(folder.path(), Some(user), Some(group)).unwrap();
        }
        let server = Self { folder, ids };

        let password = server.folder.path().join("password");
        fs::write(&password, PASSWORD).unwrap();
        // Passwords are checked as on a real server.
        let mut create = server.command("initdb");
        create.args(["--username=postgres", "--auth=scram-sha-256", "--no-sync"]);
        let created = create.arg("--pwfile").arg(&password).output().unwrap();
        assert!(created.status.success(), "{created:?}");

        let mut start = server.command("pg_ctl");
        start.args(["start", "--wait", "--log=log"]);
        // The path of the socket's folder starts in that of the data.
        start.arg(format!(
            "--options=-c listen_addresses= -c fsync=off -k .. -p {PORT}"
        ));
        // It would hold a pipe open for as long as the server runs.
        let started = start.stdout(Stdio::null()).status().unwrap();
        let log = fs::read_to_string(server.folder.path().join("log"));
        assert!(started.success(), "{log:?}");
        server
    }

    pub fn administrator(&self) -> PgConnectOptions {
        PgConnectOptions::new_without_pgpass()
            .socket(self.folder.path())
            .port(PORT)
            .username("postgres")
            .password(PASSWORD)
            .database("postgres")
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(programs().join(program));
        command.current_dir(&self.folder).args(["-D", "data"]);
        if let Some((user, group)) = self.ids {
            command.uid(user).gid(group);
        }
        command
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let mut stop = self.command("pg_ctl");
        let _ = stop.args(["stop", "--mode=immediate"]).output();
    }
}

fn ids_of_postgres() -> (u32, u32) {
    let users = fs::read_to_string("/etc/passwd").unwrap();
    let user = users.lines().find(|line| line.starts_with("postgres:"));
    let mut ids = user.expect("no user `postgres`").split(':').skip(2);
    let mut id = || ids.next().unwrap().parse().unwrap();
    (id(), id())
}

/// Debian does not put `initdb` and `postgres` on the `PATH`.
fn programs() -> PathBuf {
    let path = env::var_os("PATH").unwrap_or_default();
    let versions = fs::read_dir("/usr/lib/postgresql").into_iter().flatten();
    let of_debian = versions.map(|version| version.unwrap().path().join("bin"));
    let has_server = |folder: &PathBuf| Path::new(folder).join("initdb").exists();
    let mut folders = env::split_paths(&path).chain(of_debian);
    folders
        .find(has_server)
        .expect("this needs PostgreSQL: install the package `postgresql`")
}
