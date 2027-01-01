//! What a running app has from the host beside its files and its database: its settings, its own keys and values, and its entry in the registry.
//!
//! All VMs of the app share one [`Services`], also those that start again. Scripts reach it through [`current`], and its functions check what the manifest
//! asks for. They can be awaited in a VM: what waits for PostgreSQL runs on the server's runtime, because a connection is shared by all apps, and would
//! stop with the runtime of the VM that has opened it.

use std::{
    cell::RefCell,
    io::{self, Write},
    mem,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use serde_json::Value;
use tokio::{
    runtime::Handle,
    sync::{Mutex, Semaphore},
    time::Instant,
};

use crate::{
    app::{App, Name, Version},
    kv_store::{KvError, KvStore, LONGEST_OPERATION, REGISTRY_OWNER, check_key, end_by},
    logs::{Event, Failure, Logs},
    settings::{self, Settings},
};

/// At the same time, of all VMs of the app. Their values are in the server's memory, where the limit of a VM does not count them.
pub const MOST_OPERATIONS: usize = 16;

pub struct Services {
    app: Name,
    settings: Arc<Settings>,
    has_kv: bool,
    has_registry: bool,
    store: Arc<KvStore>,
    server: Handle,
    room: Arc<Semaphore>,
    /// Locked while something is published, so that nothing of this version comes behind what the next one publishes.
    entry: Mutex<Entry>,
    /// Another version is live, or none.
    is_replaced: AtomicBool,
}

/// What the app shows in the registry.
enum Entry {
    /// The last one that was put there, until this version is live. It goes with a version that never is.
    Held(Option<Value>),
    /// The store has it.
    Live,
}

impl Services {
    /// With logs that nobody reads.
    #[cfg(test)]
    pub fn new(app: &App, store: Arc<KvStore>) -> Self {
        Self::with_logs(app, store, Arc::default())
    }

    /// For one start of the app. This must be called in the server's runtime.
    pub fn with_logs(app: &App, store: Arc<KvStore>, logs: Arc<Logs>) -> Self {
        let manifest = app.manifest.as_ref();
        let version = manifest.and_then(|manifest| manifest.version.clone());
        let vars = manifest.map(|manifest| manifest.vars.clone());
        let is_owner = app.name.to_string() == REGISTRY_OWNER;
        Self {
            app: app.name.clone(),
            settings: Arc::new(Settings::new(
                app.name.clone(),
                version,
                vars.unwrap_or_default(),
                logs,
            )),
            has_kv: manifest.is_some_and(|manifest| manifest.grants("@neocloud/kv")),
            // The name of the app is not always in the manifest.
            has_registry: manifest.is_some_and(|manifest| {
                manifest.uses_registry && (manifest.owns_registry || !is_owner)
            }),
            store,
            server: Handle::current(),
            room: Arc::new(Semaphore::new(MOST_OPERATIONS)),
            entry: Mutex::new(Entry::Held(None)),
            is_replaced: AtomicBool::new(false),
        }
    }

    /// So many VMs may start at the same time, so that each has room for an operation while it does.
    pub fn most_starts(&self) -> usize {
        if self.has_kv || self.has_registry {
            MOST_OPERATIONS
        } else {
            usize::MAX
        }
    }

    /// Whether the app may `require("kv://apps/registry")`.
    #[cfg(test)]
    pub fn has_registry(&self) -> bool {
        self.has_registry
    }

    /// For a version that is kept and starts without going live. Its warnings then name it.
    pub fn set_version(&self, version: Version) {
        self.settings.set_deployment(version);
    }

    /// Tells operators that the app has failed while it ran.
    pub fn report_failure(&self, failure: Failure) {
        self.settings.report(Event::AppFailed, Some(failure));
    }

    /// Once this version is kept, and the server answers with it. What it has published while it started is only now in the registry. A problem with that
    /// does not undo the deployment.
    pub async fn go_live(&self, version: Version) {
        self.settings.set_deployment(version);
        let mut entry = self.entry.lock().await;
        if self.is_replaced() {
            return;
        }
        let Entry::Held(Some(value)) = mem::replace(&mut *entry, Entry::Live) else {
            return;
        };
        let app = self.app.to_string();
        if let Err(problem) = self.store.registry_put(&self.app, &app, &value).await {
            // Goes on if nobody can read it.
            let _ = writeln!(
                io::stderr(),
                "{app}: its entry is not in the registry: {problem}"
            );
        }
    }

    /// Once this returns, this version publishes nothing any more, also not with the requests that it still has.
    pub async fn end(&self) {
        // First, so that this waits for one operation at most.
        self.is_replaced.store(true, Ordering::Release);
        drop(self.entry.lock().await);
    }

    pub fn is_replaced(&self) -> bool {
        self.is_replaced.load(Ordering::Acquire)
    }

    /// `None` if there is nothing. A `null` that was put there is a value.
    pub async fn kv_get(self: &Arc<Self>, key: &str) -> Result<Option<Value>, KvError> {
        let (this, key) = self.with_kv(key)?;
        self.on_server(async move { this.store.get(&this.app, &key).await })
            .await
    }

    pub async fn kv_put(self: &Arc<Self>, key: &str, value: Value) -> Result<(), KvError> {
        let (this, key) = self.with_kv(key)?;
        self.on_server(async move { this.store.put(&this.app, &key, &value).await })
            .await
    }

    /// Whether it was there.
    pub async fn kv_delete(self: &Arc<Self>, key: &str) -> Result<bool, KvError> {
        let (this, key) = self.with_kv(key)?;
        self.on_server(async move { this.store.delete(&this.app, &key).await })
            .await
    }

    /// `key` has to be the name of the app. Before this version is live, this only checks the entry and holds it.
    pub async fn registry_put(self: &Arc<Self>, key: &str, value: Value) -> Result<(), KvError> {
        let this = self.with_registry()?;
        check_key(key)?;
        let key = key.to_owned();
        // Also for the wait for `entry`, which is not the store's.
        let deadline = Instant::now() + LONGEST_OPERATION;
        self.on_server(async move { end_by(deadline, this.publish(&key, value)).await })
            .await
    }

    /// The names of apps with their entries: of all of them for the owner, and only the own one for any other app.
    pub async fn registry_list(
        self: &Arc<Self>,
        limit: usize,
    ) -> Result<Vec<(String, Value)>, KvError> {
        let this = self.with_registry()?;
        self.on_server(async move { this.store.registry_list(&this.app, limit).await })
            .await
    }

    async fn publish(&self, key: &str, value: Value) -> Result<(), KvError> {
        let mut entry = self.entry.lock().await;
        if self.is_replaced() {
            return Err(KvError::Replaced);
        }
        match &mut *entry {
            Entry::Held(held) => {
                let valid = self.store.validate_registry_put(&self.app, key, &value);
                valid.await?;
                *held = Some(value);
                Ok(())
            }
            Entry::Live => self.store.registry_put(&self.app, key, &value).await,
        }
    }

    /// For an operation that outlives the call of a script. The key is only copied if it is no longer than one may be.
    fn with_kv(self: &Arc<Self>, key: &str) -> Result<(Arc<Self>, String), KvError> {
        if !self.has_kv {
            return Err(KvError::NotGranted);
        }
        check_key(key)?;
        Ok((self.clone(), key.to_owned()))
    }

    fn with_registry(self: &Arc<Self>) -> Result<Arc<Self>, KvError> {
        self.has_registry
            .then(|| self.clone())
            .ok_or(KvError::NotGranted)
    }

    /// It goes on if the script ends, for as long as the store lets it.
    async fn on_server<T: Send + 'static>(
        &self,
        operation: impl Future<Output = Result<T, KvError>> + Send + 'static,
    ) -> Result<T, KvError> {
        let place = self.room.clone().try_acquire_owned();
        let place = place.map_err(|_| KvError::Busy)?;
        let done = self.server.spawn(async move {
            let _place = place;
            operation.await
        });
        // It is only missing if the server ends.
        done.await.unwrap_or(Err(KvError::Unavailable))
    }
}

thread_local! {
    /// Those of the app whose VM this thread runs.
    static SERVICES: RefCell<Option<Arc<Services>>> = const { RefCell::new(None) };
}

/// Runs scripts that get these services, with their settings.
pub fn connect<R>(services: Arc<Services>, run: impl FnOnce() -> R) -> R {
    let settings = services.settings.clone();
    SERVICES.set(Some(services));
    let result = settings::connect(settings, run);
    SERVICES.set(None);
    result
}

/// Those of the app that runs on this thread. A function for scripts asks for them before it awaits anything.
pub fn current() -> Result<Arc<Services>, KvError> {
    SERVICES
        .with_borrow(Clone::clone)
        .ok_or(KvError::NotGranted)
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, thread};

    use serde_json::json;

    use crate::{
        app::{AppFiles, MAIN},
        logs::Reason,
    };

    use super::*;

    const DESKTOP: &str = r#"{
        "app": "apps",
        "apis": ["neocloud:http"],
        "resources": { "kv": { "registry": { "share": "*" } } },
        "resource_allowlist": ["kv://apps/registry"]
    }"#;

    fn start(store: &Arc<KvStore>, name: &str, manifest: Option<&str>) -> Arc<Services> {
        let mut files = BTreeMap::from([(MAIN.to_owned(), Vec::new())]);
        if let Some(manifest) = manifest {
            files.insert(crate::manifest::FILE.to_owned(), manifest.into());
        }
        let app = App::new(Name::new(name).unwrap(), AppFiles::from(files)).unwrap();
        Arc::new(Services::new(&app, store.clone()))
    }

    fn entry(value: &str) -> Result<Vec<(String, Value)>, KvError> {
        Ok(vec![("apps".to_owned(), json!(value))])
    }

    #[tokio::test]
    async fn an_entry_is_published_only_once_its_version_is_live() {
        let store = Arc::new(KvStore::in_memory());
        let first = start(&store, "apps", Some(DESKTOP));
        first.registry_put("apps", json!("1")).await.unwrap();
        assert_eq!(first.registry_list(10).await, Ok(Vec::new()));
        first.go_live(Version::FIRST).await;
        assert_eq!(first.registry_list(10).await, entry("1"));

        // One that does not get to be live leaves nothing.
        let failed = start(&store, "apps", Some(DESKTOP));
        failed.registry_put("apps", json!("2")).await.unwrap();
        drop(failed);
        assert_eq!(first.registry_list(10).await, entry("1"));
        first.registry_put("apps", json!("1b")).await.unwrap();
        assert_eq!(first.registry_list(10).await, entry("1b"));

        // The last of several counts, and a wrong one changes nothing.
        let next = start(&store, "apps", Some(DESKTOP));
        next.registry_put("apps", json!("3")).await.unwrap();
        next.registry_put("apps", json!("4")).await.unwrap();
        let other = next.registry_put("notes", json!("5")).await;
        assert_eq!(other, Err(KvError::NotOwnKey));
        first.end().await;
        next.go_live(Version::new(2).unwrap()).await;
        assert_eq!(next.registry_list(10).await, entry("4"));
        let late = first.registry_put("apps", json!("1c")).await;
        assert_eq!(late, Err(KvError::Replaced));
        assert_eq!(next.registry_list(10).await, entry("4"));
    }

    #[tokio::test]
    async fn a_version_that_was_replaced_before_it_went_live_publishes_nothing() {
        let store = Arc::new(KvStore::in_memory());
        let services = start(&store, "apps", Some(DESKTOP));
        services.registry_put("apps", json!("1")).await.unwrap();
        services.end().await;
        services.go_live(Version::FIRST).await;
        assert_eq!(services.registry_list(10).await, Ok(Vec::new()));
    }

    #[tokio::test]
    async fn an_app_that_was_removed_reports_nothing_to_the_next_one_of_its_name() {
        let store = Arc::new(KvStore::in_memory());
        let logs = Arc::new(Logs::default());
        let name = Name::new("shop").unwrap();
        let files = BTreeMap::from([(MAIN.to_owned(), Vec::new())]);
        let app = App::new(name.clone(), AppFiles::from(files)).unwrap();
        let start = |version| {
            logs.open(&name);
            let services = Services::with_logs(&app, store.clone(), logs.clone());
            services.set_version(version);
            services
        };
        let fail = |services: &Services| services.report_failure(Reason::Stopped.into());
        let count = || logs.read(&name, 10).map(|entries| entries.len());

        // A deployment does not end what the version before it reports.
        let first = start(Version::FIRST);
        let second = start(Version::new(2).unwrap());
        fail(&first);
        fail(&second);
        assert_eq!(count(), Some(2));

        logs.remove(&name);
        fail(&first);
        assert_eq!(count(), None);

        // The same name and version, while requests of the earlier app still run.
        let next = start(Version::FIRST);
        fail(&first);
        fail(&second);
        assert_eq!(count(), Some(0));
        fail(&next);
        assert_eq!(count(), Some(1));
    }

    #[tokio::test]
    async fn an_app_gets_only_what_its_manifest_names() {
        let store = Arc::new(KvStore::in_memory());
        let kv = r#"{ "apis": ["neocloud:kv"] }"#;
        let shop = start(&store, "shop", Some(kv));
        shop.kv_put("a", json!(1)).await.unwrap();
        assert_eq!(shop.kv_get("a").await, Ok(Some(json!(1))));
        assert_eq!(shop.kv_delete("a").await, Ok(true));
        let refused = shop.registry_put("shop", json!(1)).await;
        assert_eq!(refused, Err(KvError::NotGranted));

        let allowlist = r#"{ "resource_allowlist": ["kv://apps/registry"] }"#;
        for (name, manifest) in [("shop", None), ("shop", Some("{}")), ("apps", Some(kv))] {
            let services = start(&store, name, manifest);
            assert!(!services.has_registry());
            let list = services.registry_list(10).await;
            assert_eq!(list, Err(KvError::NotGranted));
        }
        for manifest in [None, Some("{}"), Some(allowlist)] {
            let services = start(&store, "shop", manifest);
            assert_eq!(services.kv_get("a").await, Err(KvError::NotGranted));
        }
        // There is no owner that shares it.
        let publisher = start(&store, "notes", Some(allowlist));
        assert!(publisher.has_registry());
        let put = publisher.registry_put("notes", json!(1)).await;
        assert_eq!(put, Err(KvError::NotShared));
        // The owner has to say that it is one.
        assert!(!start(&store, "apps", Some(allowlist)).has_registry());
    }

    #[tokio::test]
    async fn an_app_has_a_few_operations_at_once() {
        let store = Arc::new(KvStore::in_memory());
        let shop = start(&store, "shop", Some(r#"{ "apis": ["neocloud:kv"] }"#));
        let places = shop.room.clone().acquire_many_owned(MOST_OPERATIONS as u32);
        let places = places.await.unwrap();
        assert_eq!(shop.kv_get("a").await, Err(KvError::Busy));
        drop(places);
        assert_eq!(shop.kv_get("a").await, Ok(None));
    }

    #[tokio::test]
    async fn publishers_that_wait_for_each_other_have_one_limit() {
        let store = Arc::new(KvStore::in_memory());
        let services = start(&store, "apps", Some(DESKTOP));
        services.go_live(Version::FIRST).await;
        let turn = store.turn_of(&services.app).lock_owned().await;
        let start = Instant::now();
        let (first, second) = tokio::join!(
            services.registry_put("apps", json!("1")),
            services.registry_put("apps", json!("2")),
        );
        let unavailable = Err(KvError::Unavailable);
        assert_eq!((first, second), (unavailable, unavailable));
        let elapsed = start.elapsed();
        assert!(elapsed < LONGEST_OPERATION * 3 / 2, "{elapsed:?}");

        // Neither comes later.
        drop(turn);
        assert_eq!(services.registry_list(10).await, Ok(Vec::new()));
        services.registry_put("apps", json!("3")).await.unwrap();
        assert_eq!(services.registry_list(10).await, entry("3"));
    }

    /// As in a VM, whose thread has a runtime of its own.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_thread_with_another_runtime_has_the_services_while_it_is_connected() {
        let store = Arc::new(KvStore::in_memory());
        let shop = start(&store, "shop", Some(r#"{ "apis": ["neocloud:kv"] }"#));
        let of_thread = shop.clone();
        let vm = thread::spawn(move || {
            assert!(current().is_err());
            connect(of_thread, || {
                let runtime = tokio::runtime::Builder::new_current_thread().build();
                let put = async { current()?.kv_put("a", json!(1)).await };
                runtime.unwrap().block_on(put).unwrap();
            });
            assert!(current().is_err());
        });
        tokio::task::spawn_blocking(|| vm.join())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(shop.kv_get("a").await, Ok(Some(json!(1))));
    }
}
