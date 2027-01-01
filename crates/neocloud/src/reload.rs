//! Loads the app of `neocloud dev` again when its files change. Until the changed one runs, the one before answers.

use std::{
    io::{self, Write},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use tokio::{
    select,
    task::spawn_blocking,
    time::{Instant, sleep},
};

use crate::{
    app::{App, Name, Version},
    apps::{Apps, NotStarted, State},
};

/// Between two looks at the folder. A change counts once two of them in a row have found the same.
const PAUSE: Duration = Duration::from_millis(250);
/// Before the same files are tried again, if only their database was missing.
const PAUSE_WITHOUT_DATABASE: Duration = Duration::from_secs(5);

/// What a look at the folder gives: an app, or why it is none.
type Found = Result<Arc<App>, String>;

pub struct Reload {
    apps: Arc<Apps>,
    folder: PathBuf,
    /// Stays the same, because the URL and the data of the app belong to it.
    name: Name,
    live: Arc<App>,
    /// By the last look. It can be a file that is only half written.
    found: Found,
    /// The last one that was tried, so that each is tried and reported once.
    tried: Found,
    /// Only if `tried` had no database, which can come back without a change of the files.
    retry: Option<Retry>,
}

struct Retry {
    at: Instant,
    /// Why the last try failed, so that the same is not reported again.
    reported: String,
}

impl Reload {
    /// `live` is from `folder`, and `apps` answers with it.
    pub fn new(apps: Arc<Apps>, live: Arc<App>, folder: PathBuf) -> Self {
        Self {
            apps,
            folder,
            name: live.name.clone(),
            found: Ok(live.clone()),
            tried: Ok(live.clone()),
            retry: None,
            live,
        }
    }

    /// Never ends.
    pub async fn keep_up(mut self) {
        loop {
            sleep(PAUSE).await;
            let Some(result) = self.look().await else {
                continue;
            };
            let name = &self.name;
            // Goes on if nobody can read it.
            let _ = match result {
                Ok(()) => writeln!(io::stdout(), "{name} runs as it was last saved"),
                Err(problem) => writeln!(
                    io::stderr(),
                    "{problem}\n{name}: the last version that worked goes on"
                ),
            };
        }
    }

    /// Whether the app now runs as it is in the folder. `None` if there is nothing new to try or to report.
    async fn look(&mut self) -> Option<Result<(), String>> {
        let found = self.read().await;
        let is_settled = is_same(&found, &self.found);
        self.found = found;
        if !is_settled {
            return None;
        }
        if is_same(&self.found, &self.tried) {
            if Instant::now() < self.retry.as_ref()?.at {
                return None;
            }
        } else {
            self.tried = self.found.clone();
            self.retry = None;
        }
        self.take_over().await
    }

    async fn read(&self) -> Found {
        let (folder, name) = (self.folder.clone(), self.name.clone());
        let read = spawn_blocking(move || {
            let app = App::from_folder(&folder)?;
            if app.name != name {
                return Err(format!(
                    "{name}: its name is now `{}`, which needs a new start of `neocloud dev`",
                    app.name
                ));
            }
            Ok(Arc::new(app))
        });
        read.await.unwrap_or_else(|error| Err(error.to_string()))
    }

    /// Gives the requests to what was tried last, if that starts. `None` if there is nothing new to report.
    async fn take_over(&mut self) -> Option<Result<(), String>> {
        let app = match self.tried.clone() {
            Ok(app) => app,
            Err(problem) => return Some(Err(problem)),
        };
        if app.files == self.live.files {
            // A change that failed was undone.
            return Some(Ok(()));
        }
        let started = match &mut self.retry {
            None => self.apps.start(app.clone()).await,
            Some(retry) => {
                // For when the start is given up.
                retry.at = Instant::now() + PAUSE_WITHOUT_DATABASE;
                self.start_unless_changed(app.clone()).await?
            }
        };
        let earlier = self.retry.take();
        match started {
            Ok(started) => {
                self.apps
                    .activate(self.name.clone(), Version::FIRST, started)
                    .await;
                self.live = app;
                Some(Ok(()))
            }
            Err(NotStarted::App(not_serving)) => Some(Err(not_serving.problem)),
            Err(problem @ NotStarted::Database(..)) => {
                let problem = problem.to_string();
                let is_new = earlier.is_none_or(|earlier| earlier.reported != problem);
                self.retry = Some(Retry {
                    at: Instant::now() + PAUSE_WITHOUT_DATABASE,
                    reported: problem.clone(),
                });
                is_new.then_some(Err(problem))
            }
        }
    }

    /// A PostgreSQL that does not answer can take many seconds each time. So this gives up, with `None`, once the folder has something else.
    async fn start_unless_changed(&self, app: Arc<App>) -> Option<Result<State, NotStarted>> {
        let changed = async {
            loop {
                sleep(PAUSE).await;
                if !is_same(&self.read().await, &self.tried) {
                    return;
                }
            }
        };
        select! {
            started = self.apps.start(app) => Some(started),
            () = changed => None,
        }
    }
}

fn is_same(one: &Found, other: &Found) -> bool {
    match (one, other) {
        (Ok(one), Ok(other)) => one.files == other.files,
        (Err(one), Err(other)) => one == other,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use app_databases::AppDatabases;
    use sqlx::postgres::PgConnectOptions;
    use tempfile::TempDir;
    use tokio::{join, net::TcpListener, time::timeout};

    use super::*;
    use crate::{app::MAIN, kv_store::KvStore, manifest, running::RunningApp};

    const WORKS: &str = r#"require("@lute/net/server").serve(function() return "" end)"#;
    const HANDLES: &str = "require('@neocloud/http').on_request(function() end)";
    const WITHOUT_SQL: &str = r#"{ "apis": ["neocloud:http"] }"#;
    const WITH_SQL: &str = r#"{ "apis": ["neocloud:http", "neocloud:sql"] }"#;

    /// Of an app `shop` that runs.
    async fn reload(dir: &TempDir) -> Reload {
        let folder = dir.path().join("shop");
        fs::create_dir(&folder).unwrap();
        save(&folder, MAIN, WORKS);
        start(folder, None).await
    }

    /// Of an app `shop` that runs and uses no database. The PostgreSQL for its changes is at this port.
    async fn reload_with_postgresql(dir: &TempDir, port: u16) -> Reload {
        let folder = dir.path().join("shop");
        fs::create_dir(&folder).unwrap();
        save(&folder, MAIN, HANDLES);
        save(&folder, manifest::FILE, WITHOUT_SQL);
        let server = PgConnectOptions::new_without_pgpass()
            .host("127.0.0.1")
            .port(port);
        start(folder, Some(AppDatabases::new(server))).await
    }

    async fn start(folder: PathBuf, databases: Option<AppDatabases>) -> Reload {
        let app = Arc::new(App::from_folder(&folder).unwrap());
        let apps = Arc::new(Apps::new(1, 0, databases, KvStore::in_memory()));
        let started = apps.start(app.clone()).await;
        let started = started.ok().expect("it does not start");
        apps.activate(app.name.clone(), Version::FIRST, started)
            .await;
        Reload::new(apps, app, folder)
    }

    fn save(folder: &Path, file: &str, content: &str) {
        fs::write(folder.join(file), content).unwrap();
    }

    /// Nothing listens there.
    async fn closed_port() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        listener.local_addr().unwrap().port()
    }

    /// As if the pause were over.
    fn make_due(reload: &mut Reload) {
        reload.retry.as_mut().expect("it does not try again").at = Instant::now();
    }

    /// As if PostgreSQL were back: with none at all, no database fails to open.
    fn end_outage(reload: &mut Reload) {
        reload.apps = Arc::new(Apps::new(1, 0, None, KvStore::in_memory()));
    }

    fn running(reload: &Reload) -> Arc<RunningApp> {
        match reload.apps.get(&reload.name).unwrap().state {
            State::Running(app) => app,
            _ => panic!("it does not run"),
        }
    }

    #[tokio::test]
    async fn a_change_counts_once_it_has_settled() {
        let dir = TempDir::new().unwrap();
        let mut reload = reload(&dir).await;
        let first = running(&reload);
        assert_eq!(reload.look().await, None);

        let changed = format!("{WORKS} -- changed");
        save(&reload.folder, MAIN, "half of");
        assert_eq!(reload.look().await, None);
        save(&reload.folder, MAIN, &changed);
        assert_eq!(reload.look().await, None);
        assert!(Arc::ptr_eq(&running(&reload), &first));
        assert_eq!(reload.look().await, Some(Ok(())));
        let second = running(&reload);
        assert_eq!(second.app.files.get(MAIN), Some(changed.as_bytes()));
        assert!(first.services.is_replaced());
        assert_eq!(reload.look().await, None);
        assert!(Arc::ptr_eq(&running(&reload), &second));
    }

    #[tokio::test]
    async fn a_change_that_fails_is_tried_once_and_can_be_undone() {
        let dir = TempDir::new().unwrap();
        let mut reload = reload(&dir).await;
        let first = running(&reload);
        for (file, content, expected) in [
            (MAIN, "error('no pears')", "no pears"),
            (manifest::FILE, "{", "EOF while parsing"),
            (manifest::FILE, r#"{ "app": "blog" }"#, "is now `blog`"),
        ] {
            save(&reload.folder, file, content);
            assert_eq!(reload.look().await, None);
            let problem = reload.look().await.unwrap().unwrap_err();
            assert!(problem.contains(expected), "{problem}");
            assert_eq!(reload.look().await, None, "{content}");
            assert!(Arc::ptr_eq(&running(&reload), &first));
            assert!(!first.services.is_replaced());
        }

        fs::remove_file(reload.folder.join(manifest::FILE)).unwrap();
        save(&reload.folder, MAIN, WORKS);
        assert_eq!(reload.look().await, None);
        assert_eq!(reload.look().await, Some(Ok(())));
        // It has run all the time.
        assert!(Arc::ptr_eq(&running(&reload), &first));
    }

    #[tokio::test]
    async fn the_same_files_are_tried_again_until_there_is_a_database() {
        let dir = TempDir::new().unwrap();
        let mut reload = reload_with_postgresql(&dir, closed_port().await).await;
        let first = running(&reload);
        save(&reload.folder, manifest::FILE, WITH_SQL);
        assert_eq!(reload.look().await, None);
        let problem = reload.look().await.unwrap().unwrap_err();
        assert!(problem.contains("cannot prepare"), "{problem}");

        make_due(&mut reload);
        // It fails in the same way, which is not reported again.
        assert_eq!(reload.look().await, None);
        let pause = reload.retry.as_ref().unwrap().at - Instant::now();
        assert!(pause > PAUSE, "{pause:?}");
        assert!(Arc::ptr_eq(&running(&reload), &first));

        end_outage(&mut reload);
        // Not before the pause is over.
        assert_eq!(reload.look().await, None);
        make_due(&mut reload);
        assert_eq!(reload.look().await, Some(Ok(())));
        let second = running(&reload);
        let manifest = second.app.files.get(manifest::FILE);
        assert_eq!(manifest, Some(WITH_SQL.as_bytes()));
        assert!(reload.retry.is_none());
        assert_eq!(reload.look().await, None);
    }

    #[tokio::test]
    async fn a_mistake_in_the_code_ends_the_tries() {
        let dir = TempDir::new().unwrap();
        let mut reload = reload_with_postgresql(&dir, closed_port().await).await;
        save(&reload.folder, manifest::FILE, WITH_SQL);
        save(&reload.folder, MAIN, "error('no pears')");
        assert_eq!(reload.look().await, None);
        assert!(reload.look().await.unwrap().is_err());

        end_outage(&mut reload);
        make_due(&mut reload);
        let problem = reload.look().await.unwrap().unwrap_err();
        assert!(problem.contains("no pears"), "{problem}");
        assert!(reload.retry.is_none());
        assert_eq!(reload.look().await, None);
    }

    #[tokio::test]
    async fn a_change_does_not_wait_for_another_try_without_an_answer() {
        let dir = TempDir::new().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut reload = reload_with_postgresql(&dir, port).await;
        let first = running(&reload);
        let folder = reload.folder.clone();
        save(&folder, manifest::FILE, WITH_SQL);
        assert_eq!(reload.look().await, None);
        // The first try fails at once.
        let hang_up = async { drop(listener.accept().await.unwrap()) };
        let (result, ()) = join!(reload.look(), hang_up);
        assert!(result.unwrap().is_err());

        // From here on, the system takes connections, and nobody answers.
        make_due(&mut reload);
        let undo = async {
            sleep(PAUSE).await;
            save(&folder, manifest::FILE, WITHOUT_SQL);
        };
        // Less than a start waits for PostgreSQL.
        let look = timeout(Duration::from_secs(5), reload.look());
        let (result, ()) = join!(look, undo);
        assert_eq!(result.expect("it waits for PostgreSQL"), None);

        assert_eq!(reload.look().await, None);
        assert_eq!(reload.look().await, Some(Ok(())));
        assert!(reload.retry.is_none());
        assert!(Arc::ptr_eq(&running(&reload), &first));
        assert!(!first.services.is_replaced());
    }
}
