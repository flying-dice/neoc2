//! Loads the app of `neocloud dev` again when its files change. Until the changed one runs, the one before answers.

use std::{
    io::{self, Write},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use tokio::{task::spawn_blocking, time::sleep};

use crate::{
    app::{App, Name, Version},
    apps::Apps,
};

/// Between two looks at the folder. A change counts once two of them in a row have found the same.
const PAUSE: Duration = Duration::from_millis(250);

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

    /// Whether the app now runs as it is in the folder. `None` if there is nothing new to try.
    async fn look(&mut self) -> Option<Result<(), String>> {
        let found = self.read().await;
        let is_settled = is_same(&found, &self.found);
        self.found = found;
        if !is_settled || is_same(&self.found, &self.tried) {
            return None;
        }
        self.tried = self.found.clone();
        Some(self.take_over().await)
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

    /// Gives the requests to what was tried last, if that starts.
    async fn take_over(&mut self) -> Result<(), String> {
        let app = self.tried.clone()?;
        if app.files == self.live.files {
            // A change that failed was undone.
            return Ok(());
        }
        let started = self.apps.start(app.clone()).await;
        let started = started.map_err(|problem| problem.to_string())?;
        self.apps
            .activate(self.name.clone(), Version::FIRST, started)
            .await;
        self.live = app;
        Ok(())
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

    use tempfile::TempDir;

    use super::*;
    use crate::{app::MAIN, apps::State, kv_store::KvStore, manifest, running::RunningApp};

    const WORKS: &str = r#"require("@lute/net/server").serve(function() return "" end)"#;

    /// Of an app `shop` that runs.
    async fn reload(dir: &TempDir) -> Reload {
        let folder = dir.path().join("shop");
        fs::create_dir(&folder).unwrap();
        save(&folder, MAIN, WORKS);
        let app = Arc::new(App::from_folder(&folder).unwrap());
        let apps = Arc::new(Apps::new(1, 0, None, KvStore::in_memory()));
        let started = apps.start(app.clone()).await;
        let started = started.ok().expect("it does not start");
        apps.activate(app.name.clone(), Version::FIRST, started)
            .await;
        Reload::new(apps, app, folder)
    }

    fn save(folder: &Path, file: &str, content: &str) {
        fs::write(folder.join(file), content).unwrap();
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
}
