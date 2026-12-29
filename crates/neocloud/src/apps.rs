//! The apps that this server answers with.

use std::{
    collections::BTreeMap,
    error::Error,
    fmt::{self, Display, Formatter},
    sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard},
    time::Duration,
};

use app_databases::AppDatabases;
use sqlx_module::Pool;
use tokio::{sync::Notify, time::timeout};

use crate::{
    app::{App, Name, Version},
    body::Rooms,
    running::RunningApp,
};

pub type AnyError = Box<dyn Error + Send + Sync>;

/// For the login and the database of an app.
const LONGEST_PREPARATION: Duration = Duration::from_secs(10);
/// As in the NeoCloud before this one.
const LONGEST_STATEMENT: &str = "10s";
/// For its rows, and for each message from PostgreSQL, since they are in the server's memory before the limit of a VM counts them.
const MOST_BYTES_OF_A_QUERY: usize = 16 << 20;

pub struct Apps {
    /// For each app.
    vms: usize,
    /// Of the server.
    port: u16,
    /// Each app gets one of its own, if there is a PostgreSQL.
    databases: Option<AppDatabases>,
    by_name: RwLock<BTreeMap<Name, Live>>,
    /// Also of apps that are gone, while something still holds their room.
    rooms: Mutex<BTreeMap<Name, Rooms>>,
    /// Wakes all who wait in [`Self::once_started`].
    changed: Notify,
}

/// The version of an app that this server answers with.
#[derive(Clone)]
pub struct Live {
    pub version: Version,
    pub state: State,
}

#[derive(Clone)]
pub enum State {
    /// Since the server has started. This has its turn soon.
    Starting,
    Running(Arc<RunningApp>),
    /// It did not start with the server.
    Failed,
}

pub enum NotStarted {
    /// With what is wrong with the app.
    App(String),
    /// There is no database for this app now.
    Database(Name, AnyError),
}

impl Display for NotStarted {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::App(problem) => formatter.write_str(problem),
            Self::Database(app, error) => write!(formatter, "{app}: {error}"),
        }
    }
}

impl Apps {
    pub fn new(vms: usize, port: u16, databases: Option<AppDatabases>) -> Self {
        Self {
            vms,
            port,
            databases,
            by_name: RwLock::default(),
            rooms: Mutex::default(),
            changed: Notify::new(),
        }
    }

    /// No request reaches it before [`Self::set`].
    pub async fn start(&self, app: Arc<App>) -> Result<State, NotStarted> {
        let database = self.open_database(&app.name).await;
        let database = database.map_err(|error| NotStarted::Database(app.name.clone(), error))?;
        let rooms = self.rooms_of(&app.name);
        let running = RunningApp::start(app, rooms, self.vms, self.port, database).await;
        let running = running.map_err(NotStarted::App)?;
        Ok(State::Running(Arc::new(running)))
    }

    /// The same for all versions of an app, also one that is removed and deployed again, as long as something holds them. So a new version does not add to
    /// what an app may hold.
    fn rooms_of(&self, app: &Name) -> Rooms {
        // Nothing panics while it is locked.
        let mut rooms = self.rooms.lock().unwrap_or_else(PoisonError::into_inner);
        rooms.retain(|_, rooms| rooms.are_held());
        rooms.entry(app.clone()).or_default().clone()
    }

    /// Each start has a pool of its own, which closes after the last VM that uses it.
    async fn open_database(&self, app: &Name) -> Result<Option<Arc<Pool>>, AnyError> {
        let Some(databases) = &self.databases else {
            return Ok(None);
        };
        let app = app.to_string();
        let database = timeout(LONGEST_PREPARATION, databases.open(&app)).await;
        let database = database.map_err(|_| "PostgreSQL does not answer")??;
        let database = database.options([("statement_timeout", LONGEST_STATEMENT)]);
        let pool = Pool::new(database, MOST_BYTES_OF_A_QUERY).map_err(|error| error.to_string())?;
        Ok(Some(Arc::new(pool)))
    }

    /// In place of an earlier one, which still answers the requests that it has.
    pub fn set(&self, name: Name, version: Version, state: State) {
        let earlier = self.change().insert(name, Live { version, state });
        // Not while the lock is held.
        drop(earlier);
        self.changed.notify_waiters();
    }

    /// Waits while it is [`State::Starting`]. `None` if there is no such app.
    pub async fn once_started(&self, name: &Name) -> Option<State> {
        loop {
            // From here on it hears of changes, also of one before it waits.
            let changed = self.changed.notified();
            let state = self.get(name)?.state;
            if !matches!(state, State::Starting) {
                return Some(state);
            }
            changed.await;
        }
    }

    pub fn get(&self, name: &Name) -> Option<Live> {
        self.read().get(name).cloned()
    }

    /// `false` if there is none.
    pub fn remove(&self, name: &Name) -> bool {
        let removed = self.change().remove(name);
        self.changed.notify_waiters();
        removed.is_some()
    }

    pub fn list(&self) -> Vec<(Name, Live)> {
        let apps = self.read();
        let apps = apps.iter();
        apps.map(|(name, live)| (name.clone(), live.clone()))
            .collect()
    }

    // Nothing panics while it is locked.

    fn read(&self) -> RwLockReadGuard<'_, BTreeMap<Name, Live>> {
        self.by_name.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self) -> RwLockWriteGuard<'_, BTreeMap<Name, Live>> {
        self.by_name.write().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{Body, ROOM_FOR_ANSWERS};

    #[test]
    fn an_app_keeps_its_rooms_while_something_holds_them() {
        let apps = Apps::new(1, 0, None);
        let [shop, blog] = ["shop", "blog"].map(|name| Name::new(name).unwrap());
        let running = apps.rooms_of(&shop);
        assert!(Arc::ptr_eq(&apps.rooms_of(&shop).bodies, &running.bodies));
        assert!(!Arc::ptr_eq(&apps.rooms_of(&blog).bodies, &running.bodies));

        let mut unread = Body::new(running.answers.clone());
        unread.add(b"pears").unwrap();
        drop(running);
        let next = apps.rooms_of(&shop);
        assert_eq!(next.answers.available_permits(), ROOM_FOR_ANSWERS - 5);

        drop((next, unread));
        apps.rooms_of(&blog);
        let rooms = apps.rooms.lock().unwrap();
        assert_eq!(rooms.keys().collect::<Vec<_>>(), [&blog]);
    }
}
