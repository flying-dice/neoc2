//! The apps that this server answers with.

use std::{
    collections::BTreeMap,
    error::Error,
    fmt::{self, Display, Formatter},
    sync::{
        Arc, Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use app_databases::AppDatabases;
use sqlx_module::Pool;
use tokio::{sync::Notify, time::timeout};

use crate::{
    app::{App, Name, Version},
    body::Rooms,
    database::Database,
    kv_store::KvStore,
    logs::Logs,
    running::{NotServing, RunningApp},
    services::Services,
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
    /// Of all apps. Each gets to its own part with its [`Services`].
    kv: Arc<KvStore>,
    /// Of all apps, also of some that never got to run.
    pub logs: Arc<Logs>,
    by_name: RwLock<BTreeMap<Name, Live>>,
    /// Also of apps that are gone, while something still holds their room.
    rooms: Mutex<BTreeMap<Name, Rooms>>,
    /// Wakes all who wait in [`Self::once_started`].
    changed: Notify,
    /// Random for each start of the server. Each next [`Revision`] is one more.
    first_revision: u128,
    /// How many there were.
    revisions: AtomicU64,
}

/// The version of an app that this server answers with.
#[derive(Clone)]
pub struct Live {
    pub version: Version,
    pub state: State,
    pub revision: Revision,
}

/// Names one [`Live`]. What takes the place of another has a new one, also with the same version, and so has an app whose access or source changes. None comes
/// again after a removal or a restart of the server. For clients it is an opaque text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Revision(u128);

impl Revision {
    const LENGTH: usize = 32;

    /// Takes only what [`Display`] gives.
    pub fn parse(text: &[u8]) -> Option<Self> {
        let is_digit = |byte: &u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
        if text.len() != Self::LENGTH || !text.iter().all(is_digit) {
            return None;
        }
        let text = std::str::from_utf8(text).ok()?;
        u128::from_str_radix(text, 16).ok().map(Self)
    }
}

impl Display for Revision {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:0length$x}", self.0, length = Self::LENGTH)
    }
}

#[derive(Clone)]
pub enum State {
    /// Since the server has started. This has its turn soon.
    Starting,
    Running(Arc<RunningApp>),
    /// It did not start with the server.
    Failed,
}

impl State {
    /// `None` if it does not run.
    pub fn services(&self) -> Option<Arc<Services>> {
        match self {
            Self::Running(app) => Some(app.services.clone()),
            Self::Starting | Self::Failed => None,
        }
    }
}

pub enum NotStarted {
    /// With what is wrong with the app.
    App(NotServing),
    /// There is no database for this app now.
    Database(Name, AnyError),
}

impl Display for NotStarted {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::App(not_serving) => not_serving.fmt(formatter),
            Self::Database(app, error) => write!(formatter, "{app}: {error}"),
        }
    }
}

impl Apps {
    /// Panics if the system has no random numbers. Nothing asks for any later, in the middle of a change.
    pub fn new(vms: usize, port: u16, databases: Option<AppDatabases>, kv: KvStore) -> Self {
        let mut first_revision = [0; 16];
        getrandom::fill(&mut first_revision).expect("the system has no random numbers");
        Self {
            vms,
            port,
            databases,
            kv: Arc::new(kv),
            logs: Arc::default(),
            by_name: RwLock::default(),
            rooms: Mutex::default(),
            changed: Notify::new(),
            first_revision: u128::from_ne_bytes(first_revision),
            revisions: AtomicU64::new(0),
        }
    }

    /// No request reaches it before [`Self::activate`], and what it publishes is held until then.
    pub async fn start(&self, app: Arc<App>) -> Result<State, NotStarted> {
        let database = if uses_database(&app) {
            let database = self.open_database(&app.name).await;
            database.map_err(|error| NotStarted::Database(app.name.clone(), error))?
        } else {
            None
        };
        let services = Services::with_logs(&app, self.kv.clone(), self.logs.clone());
        let running = self.start_in(self.vms, app, database, services).await?;
        Ok(State::Running(Arc::new(running)))
    }

    /// In one VM, for a version that is kept and that only the caller sends requests to. It is never activated, and has nothing of the live one but the
    /// limits of [`Self::rooms_of`]: no database, and a store and logs of its own, which are empty and end with it. What it publishes is only there.
    pub async fn start_to_test(
        &self,
        app: Arc<App>,
        version: Version,
    ) -> Result<RunningApp, NotStarted> {
        let store = Arc::new(KvStore::for_one_test());
        let services = Services::with_logs(&app, store, Arc::default());
        services.set_version(version);
        let running = self.start_in(1, app, None, services).await?;
        // Only for its own store, so that it finds its entry as it would once it is live.
        running.services.go_live(version).await;
        Ok(running)
    }

    async fn start_in(
        &self,
        vms: usize,
        app: Arc<App>,
        database: Option<Database>,
        services: Services,
    ) -> Result<RunningApp, NotStarted> {
        let rooms = self.rooms_of(&app.name);
        let services = Arc::new(services);
        let running = RunningApp::start(app, rooms, vms, self.port, database, services).await;
        running.map_err(NotStarted::App)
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
    async fn open_database(&self, app: &Name) -> Result<Option<Database>, AnyError> {
        let Some(databases) = &self.databases else {
            return Ok(None);
        };
        let app = app.to_string();
        let database = timeout(LONGEST_PREPARATION, databases.open(&app)).await;
        let database = database.map_err(|_| "PostgreSQL does not answer")??;
        let database = database.options([("statement_timeout", LONGEST_STATEMENT)]);
        let pool = Pool::new(database, MOST_BYTES_OF_A_QUERY).map_err(|error| error.to_string())?;
        Ok(Some(Database::new(pool)))
    }

    /// Gives a version the requests, once it is kept as the live one. Before that, the one before stops publishing, and then this one starts to. So no
    /// request reaches a version that still holds what it publishes. Until then, the one before answers.
    ///
    /// The caller lets no other change of this app run beside this, and does not drop it before its end.
    pub async fn activate(&self, name: Name, version: Version, state: State) {
        let earlier = self.get(&name).and_then(|live| live.state.services());
        if let Some(earlier) = earlier {
            earlier.end().await;
        }
        if let Some(services) = state.services() {
            services.go_live(version).await;
        }
        self.set(name, version, state);
    }

    /// In place of an earlier one, which still answers the requests that it has. An app that runs needs [`Self::activate`].
    pub fn set(&self, name: Name, version: Version, state: State) {
        let live = Live {
            version,
            state,
            revision: self.next_revision(),
        };
        let earlier = self.change().insert(name, live);
        // Not while the lock is held.
        drop(earlier);
        self.changed.notify_waiters();
    }

    /// For a change of what belongs to an app but not to its running version, such as its source. That version goes on. Nothing happens if there is no such
    /// app.
    pub fn renew_revision(&self, name: &Name) {
        let revision = self.next_revision();
        if let Some(live) = self.change().get_mut(name) {
            live.revision = revision;
        }
    }

    fn next_revision(&self) -> Revision {
        let count = self.revisions.fetch_add(1, Ordering::Relaxed);
        Revision(self.first_revision.wrapping_add(count.into()))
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

    /// `false` if there is none. After this, it publishes nothing any more.
    pub async fn remove(&self, name: &Name) -> bool {
        let removed = self.change().remove(name);
        self.changed.notify_waiters();
        let Some(Live { state, .. }) = removed else {
            return false;
        };
        let services = state.services();
        // Its VMs need not wait for the end of this.
        drop(state);
        if let Some(services) = services {
            services.end().await;
        }
        true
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

/// One with a manifest has to name `@neocloud/sql` there. Any other has `@sqlx`.
fn uses_database(app: &App) -> bool {
    let manifest = app.manifest.as_ref();
    manifest.is_none_or(|manifest| manifest.grants("@neocloud/sql"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use sqlx::postgres::PgConnectOptions;

    use super::*;
    use crate::{
        app::{AppFiles, MAIN},
        body::{Body, ROOM_FOR_ANSWERS},
        logs::Reason,
        manifest,
    };

    #[test]
    fn a_manifest_has_to_ask_for_the_database() {
        for (manifest, expected) in [
            (None, true),
            (Some("{}"), false),
            (
                Some(r#"{ "apis": ["neocloud:http", "neocloud:kv"] }"#),
                false,
            ),
            (Some(r#"{ "apis": ["neocloud:sql"] }"#), true),
            (Some(r#"{ "apis": ["@neocloud/sql"] }"#), true),
        ] {
            let mut files = BTreeMap::from([(MAIN.to_owned(), Vec::new())]);
            if let Some(manifest) = manifest {
                files.insert(manifest::FILE.to_owned(), manifest.into());
            }
            let app = App::new(Name::new("shop").unwrap(), AppFiles::from(files)).unwrap();
            assert_eq!(uses_database(&app), expected, "{manifest:?}");
        }
    }

    #[tokio::test]
    async fn no_revision_comes_again() {
        let shop = Name::new("shop").unwrap();
        let mut seen = Vec::new();
        // As before and after a restart of the server.
        for _ in 0..2 {
            let apps = Apps::new(1, 0, None, KvStore::in_memory());
            for is_removed in [false, false, true] {
                if is_removed {
                    assert!(apps.remove(&shop).await);
                }
                apps.set(shop.clone(), Version::FIRST, State::Failed);
                let revision = apps.get(&shop).unwrap().revision;
                assert_eq!(apps.list()[0].1.revision, revision);
                assert!(!seen.contains(&revision));
                seen.push(revision);
            }
            apps.renew_revision(&shop);
            let live = apps.get(&shop).unwrap();
            assert!(!seen.contains(&live.revision));
            assert!(live.version == Version::FIRST && matches!(live.state, State::Failed));
            seen.push(live.revision);
            // It brings back nothing.
            assert!(apps.remove(&shop).await);
            apps.renew_revision(&shop);
            assert!(apps.get(&shop).is_none());
        }
    }

    #[test]
    fn a_revision_is_read_only_as_it_is_written() {
        for number in [0, 0xab, u128::MAX] {
            let text = Revision(number).to_string();
            assert_eq!(text.len(), 32);
            assert_eq!(Revision::parse(text.as_bytes()), Some(Revision(number)));
        }
        let digits = "0123456789abcdef".repeat(2);
        for wrong in [
            String::new(),
            digits[1..].to_owned(),
            format!("{digits}0"),
            digits.to_uppercase(),
            // `from_str_radix` would take it.
            format!("+{}", &digits[1..]),
            format!("\"{digits}\""),
            format!("\"{}\"", &digits[2..]),
        ] {
            assert_eq!(Revision::parse(wrong.as_bytes()), None, "{wrong}");
        }
    }

    #[tokio::test]
    async fn a_version_gets_requests_only_once_what_it_publishes_is_live() {
        let apps = Apps::new(1, 0, None, KvStore::in_memory());
        let name = Name::new("apps").unwrap();
        let start = async || {
            let manifest = r#"{
                "app": "apps",
                "apis": ["neocloud:http"],
                "resources": { "kv": { "registry": { "share": "*" } } },
                "resource_allowlist": ["kv://apps/registry"]
            }"#;
            let script = "require('@neocloud/http').on_request(function() end)";
            let files = BTreeMap::from([
                (MAIN.to_owned(), script.as_bytes().to_vec()),
                (manifest::FILE.to_owned(), manifest.into()),
            ]);
            let app = App::new(name.clone(), AppFiles::from(files)).unwrap();
            let started = apps.start(Arc::new(app)).await;
            started.ok().expect("it does not start")
        };
        let first = start().await;
        let earlier = first.services().unwrap();
        apps.activate(name.clone(), Version::FIRST, first).await;

        let second = start().await;
        let services = second.services().unwrap();
        services.registry_put("apps", json!("2")).await.unwrap();
        // So that the store does not take the entry yet.
        let turn = apps.kv.turn_of(&name).lock_owned().await;
        let next = Version::new(2).unwrap();
        let activate = apps.activate(name.clone(), next, second);
        let look = async {
            while !earlier.is_replaced() {
                tokio::task::yield_now().await;
            }
            assert_eq!(apps.get(&name).unwrap().version, Version::FIRST);
            drop(turn);
        };
        tokio::join!(activate, look);

        assert_eq!(apps.get(&name).unwrap().version, next);
        let entry = |value: &str| Ok(vec![("apps".to_owned(), json!(value))]);
        assert_eq!(services.registry_list(10).await, entry("2"));
        services.registry_put("apps", json!("3")).await.unwrap();
        assert_eq!(services.registry_list(10).await, entry("3"));
    }

    #[tokio::test]
    async fn a_version_to_test_has_nothing_of_the_live_one() {
        // Nothing listens there, so a start that asks for the database fails.
        let server = PgConnectOptions::new_without_pgpass()
            .host("127.0.0.1")
            .port(1);
        let databases = Some(AppDatabases::new(server));
        let apps = Apps::new(1, 0, databases, KvStore::in_memory());
        let name = Name::new("apps").unwrap();
        let live = json!("live");
        apps.kv.put(&name, "a", &live).await.unwrap();
        apps.kv.registry_put(&name, "apps", &live).await.unwrap();
        apps.logs.open(&name);

        let manifest = r#"{
            "app": "apps",
            "apis": ["neocloud:http", "neocloud:kv", "neocloud:sql"],
            "resources": { "kv": { "registry": { "share": "*" } } },
            "resource_allowlist": ["kv://apps/registry"]
        }"#;
        let script = "local kv = require('@neocloud/kv')
            assert(kv.get('a') == nil)
            kv.put('a', 'tested')
            local ok, problem = pcall(require('@neocloud/sql').query, 'SELECT 1')
            assert(not ok and string.find(problem, 'has no database', 1, true), problem)
            local registry = require('kv://apps/registry')
            assert(registry:list():len() == 0)
            registry:put('apps', { title = 'tested' })
            require('@neocloud/http').on_request(function() end)";
        let files = BTreeMap::from([
            (MAIN.to_owned(), script.as_bytes().to_vec()),
            (manifest::FILE.to_owned(), manifest.into()),
        ]);
        let app = Arc::new(App::new(name.clone(), AppFiles::from(files)).unwrap());
        // The second one also has nothing of the first.
        for _ in 0..2 {
            let tested = apps.start_to_test(app.clone(), Version::FIRST).await;
            let tested = tested.unwrap_or_else(|problem| panic!("{problem}"));
            let services = &tested.services;
            assert_eq!(services.kv_get("a").await, Ok(Some(json!("tested"))));
            let own = vec![("apps".to_owned(), json!({ "title": "tested" }))];
            assert_eq!(services.registry_list(10).await, Ok(own));
            services.report_failure(Reason::Stopped.into());
        }

        assert!(apps.get(&name).is_none());
        assert_eq!(apps.kv.get(&name, "a").await, Ok(Some(live.clone())));
        let entries = apps.kv.registry_list(&name, 10).await;
        assert_eq!(entries, Ok(vec![("apps".to_owned(), live)]));
        assert!(apps.logs.read(&name, 10).unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_publisher_to_test_has_only_its_own_entry() {
        let apps = Apps::new(1, 0, None, KvStore::in_memory());
        let owner = Name::new("apps").unwrap();
        let live = json!("live");
        apps.kv.registry_put(&owner, "apps", &live).await.unwrap();

        let manifest = r#"{
            "apis": ["neocloud:http"],
            "resource_allowlist": ["kv://apps/registry"]
        }"#;
        let script = "local registry = require('kv://apps/registry')
            assert(registry:list():len() == 0)
            registry:put('notes', 'started')
            require('@neocloud/http').on_request(function() end)";
        let files = BTreeMap::from([
            (MAIN.to_owned(), script.as_bytes().to_vec()),
            (manifest::FILE.to_owned(), manifest.into()),
        ]);
        let app = App::new(Name::new("notes").unwrap(), AppFiles::from(files)).unwrap();
        let tested = apps.start_to_test(Arc::new(app), Version::FIRST).await;
        let tested = tested.unwrap_or_else(|problem| panic!("{problem}"));
        let services = &tested.services;
        let own = |value: &str| Ok(vec![("notes".to_owned(), json!(value))]);
        assert_eq!(services.registry_list(10).await, own("started"));
        // As a request does.
        services
            .registry_put("notes", json!("asked"))
            .await
            .unwrap();
        assert_eq!(services.registry_list(10).await, own("asked"));

        let entries = apps.kv.registry_list(&owner, 10).await;
        assert_eq!(entries, Ok(vec![("apps".to_owned(), live)]));
    }

    #[test]
    fn an_app_keeps_its_rooms_while_something_holds_them() {
        let apps = Apps::new(1, 0, None, KvStore::in_memory());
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
