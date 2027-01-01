//! What operators do with apps. It keeps them in a [`Store`], so that they are there again after a restart.

use std::{
    future::Future,
    io::{self, Write},
    sync::Arc,
};

use tokio::{
    sync::{Mutex, OwnedSemaphorePermit, Semaphore},
    task::spawn_blocking,
};

use crate::{
    app::{App, Name, Version},
    apps::{AnyError, Apps, Live, NotStarted, State},
    body::Body,
    logs::{Event, Failure, Reason},
    running::RunningApp,
};

/// What went wrong with a change of a [`Store`].
pub enum NotStored {
    /// It has changed nothing.
    Failed(AnyError),
    /// The store has not answered whether it has made the change.
    Unsure(AnyError),
}

/// A version that a [`Store`] has, with its times as text such as `2026-12-29T04:47:06Z`.
pub struct KeptVersion {
    pub version: Version,
    pub deployed_at: String,
    /// When it last became the live one.
    pub live_at: String,
}

/// Where deployed apps are kept, with their versions. Each change is made as a whole or not at all, and none takes for ever.
pub trait Store: Send + Sync + 'static {
    /// Fails if it does not answer now.
    fn check(&self) -> impl Future<Output = Result<(), AnyError>> + Send;
    /// As a new version of the app, which is the live one from now on. Of those before, only the ones that were live last stay.
    fn save(&self, app: &App) -> impl Future<Output = Result<Version, NotStored>> + Send;
    /// Makes a version that is kept the live one. Fails if it is not there.
    fn make_live(
        &self,
        name: &Name,
        version: Version,
    ) -> impl Future<Output = Result<(), NotStored>> + Send;
    /// The live version of each app.
    fn live(&self) -> impl Future<Output = Result<Vec<(Name, Version)>, AnyError>> + Send;
    /// `None` if there is none.
    fn load(
        &self,
        name: &Name,
        version: Version,
    ) -> impl Future<Output = Result<Option<App>, AnyError>> + Send;
    /// The newest first. None if there is no such app.
    fn versions(
        &self,
        name: &Name,
    ) -> impl Future<Output = Result<Vec<KeptVersion>, AnyError>> + Send;
    /// All its versions. Nothing happens if there is none.
    fn remove(&self, name: &Name) -> impl Future<Output = Result<(), NotStored>> + Send;
}

pub struct Deployments<S> {
    pub apps: Arc<Apps>,
    store: S,
    /// Held by each change, so that the store and the running apps get changes in the same order.
    changing: Mutex<()>,
    /// For versions that run only for a test. Each takes as much memory as an app in one VM.
    tests: Arc<Semaphore>,
}

/// So many run at the same time, beside the apps.
const MOST_TESTS: usize = 1;

/// An app that a test request can go to. It ends with this, unless it is live.
pub struct Tested {
    pub version: Version,
    pub is_live: bool,
    pub app: Arc<RunningApp>,
    /// After `app`, so that the next one starts only once this was told to end.
    _place: Option<OwnedSemaphorePermit>,
}

pub enum NotTested {
    NotThere(NotThere),
    /// Others are tested now.
    Busy,
    /// It is the live one, which has not had its turn since the server has started.
    Starting,
    DoesNotRun {
        version: Version,
        is_live: bool,
        failure: Failure,
    },
}

/// Why nothing can be read of a version.
pub enum NotThere {
    NoApp,
    NoVersion,
    /// The store has not said whether it is.
    Unknown(AnyError),
}

impl From<NotThere> for NotTested {
    fn from(problem: NotThere) -> Self {
        Self::NotThere(problem)
    }
}

pub enum NotDeployed {
    /// With what is wrong with the app.
    DoesNotRun(String),
    NotStored(NotStored),
}

pub enum NotRolledBack {
    NoApp,
    NoVersion,
    /// It is there, but did not get to be the live one.
    NotDeployed(NotDeployed),
}

impl<S: Store> Deployments<S> {
    pub fn new(apps: Arc<Apps>, store: S) -> Self {
        Self {
            apps,
            store,
            changing: Mutex::default(),
            tests: Arc::new(Semaphore::new(MOST_TESTS)),
        }
    }

    /// Fails if the store does not answer now.
    pub async fn check_store(&self) -> Result<(), AnyError> {
        self.store.check().await
    }

    /// Starts all apps that are kept. This returns before they run, and requests for an app wait until it has started.
    pub async fn restore(self: &Arc<Self>) -> Result<(), AnyError> {
        let live = self.store.live().await?;
        for (name, version) in &live {
            self.apps.set(name.clone(), *version, State::Starting);
        }
        let this = self.clone();
        tokio::spawn(async move {
            // One after the other, because each uses all cores while it starts, and has a limit for its time.
            for (name, _) in live {
                this.start_again(name).await;
            }
        });
        Ok(())
    }

    /// Loads the app only now, so that no more than one is in memory beside those that run.
    async fn start_again(&self, name: Name) {
        let _changing = self.changing.lock().await;
        let Some(Live {
            version,
            state: State::Starting,
        }) = self.apps.get(&name)
        else {
            // An operator was faster.
            return;
        };
        // So that it also has what the app says while it starts.
        self.apps.logs.open(&name);
        let started = match self.store.load(&name, version).await {
            Ok(Some(app)) => {
                let started = self.apps.start(Arc::new(app)).await;
                started.map_err(|problem| (problem.to_string(), problem.failure()))
            }
            Ok(None) => {
                self.apps.remove(&name).await;
                self.apps.logs.remove(&name);
                return;
            }
            Err(error) => Err((format!("{name}: {error}"), Reason::Database.into())),
        };
        let (state, event, failure) = match started {
            Ok(state) => (state, Event::Started, None),
            Err((problem, failure)) => {
                // Goes on if nobody can read it.
                let _ = writeln!(io::stderr(), "{problem}");
                (State::Failed, Event::StartFailed, Some(failure))
            }
        };
        self.apps.activate(name.clone(), version, state).await;
        self.apps.logs.change(&name, Some(version), event, failure);
    }

    /// Returns once the app gets the requests for its URL. `archive` is the one of [`App::from_archive`].
    pub async fn deploy(&self, name: Name, archive: Body) -> Result<Version, NotDeployed> {
        // While others wait here, they hold no more than their archives, which have a limit.
        let _changing = self.changing.lock().await;
        let deployed = name.clone();
        let unpacked = spawn_blocking(move || App::from_archive(deployed, archive.as_ref())).await;
        let app = unpacked.unwrap_or_else(|error| Err(error.to_string()));
        let app = app.map_err(|problem| {
            self.note_failure(&name, None, Reason::InvalidApp.into());
            NotDeployed::DoesNotRun(problem)
        })?;
        self.take_over(app, None).await
    }

    /// `kept` is as for [`Self::take_over`].
    fn note_failure(&self, name: &Name, kept: Option<Version>, failure: Failure) {
        let event = match kept {
            Some(_) => Event::RollbackFailed,
            None => Event::DeploymentFailed,
        };
        self.apps.logs.change(name, kept, event, Some(failure));
    }

    /// Like [`Self::deploy`], with a version that is kept.
    pub async fn roll_back(&self, name: &Name, version: Version) -> Result<(), NotRolledBack> {
        let _changing = self.changing.lock().await;
        if self.apps.get(name).is_none() {
            return Err(NotRolledBack::NoApp);
        }
        let app = self.store.load(name, version).await;
        let app = app.map_err(|error| {
            self.note_failure(name, Some(version), Reason::Database.into());
            let problem = NotStored::Failed(error);
            NotRolledBack::NotDeployed(NotDeployed::NotStored(problem))
        })?;
        let app = app.ok_or(NotRolledBack::NoVersion)?;
        let taken_over = self.take_over(app, Some(version)).await;
        taken_over.map_err(NotRolledBack::NotDeployed)?;
        Ok(())
    }

    /// Starts `app`, keeps it as the live version, and only then gives it the requests, so that a failure leaves the one before. `kept` is its version if
    /// the store has it already. The caller holds `changing`.
    async fn take_over(&self, app: App, kept: Option<Version>) -> Result<Version, NotDeployed> {
        let app = Arc::new(app);
        // So that it also has what the app says while it starts.
        self.apps.logs.open(&app.name);
        let started = self.apps.start(app.clone()).await;
        let started = started.map_err(|problem| {
            self.note_failure(&app.name, kept, problem.failure());
            match problem {
                NotStarted::App(not_serving) => NotDeployed::DoesNotRun(not_serving.problem),
                NotStarted::Database(_, error) => NotDeployed::NotStored(NotStored::Failed(error)),
            }
        })?;
        let version = match kept {
            Some(version) => {
                let made = self.store.make_live(&app.name, version).await;
                made.map(|()| version)
            }
            None => self.store.save(&app).await,
        };
        let version = version.map_err(|problem| {
            let reason = match problem {
                NotStored::Failed(_) => Reason::Database,
                NotStored::Unsure(_) => Reason::Unconfirmed,
            };
            self.note_failure(&app.name, kept, reason.into());
            NotDeployed::NotStored(problem)
        })?;
        // Every return before this drops what the new version has published.
        let name = app.name.clone();
        self.apps.activate(name, version, started).await;
        let event = match kept {
            Some(_) => Event::RolledBack,
            None => Event::Deployed,
        };
        self.apps.logs.change(&app.name, Some(version), event, None);
        Ok(version)
    }

    /// A version that is kept, with its app and whether it is live.
    pub async fn inspect(
        &self,
        name: &Name,
        version: Version,
    ) -> Result<(KeptVersion, App, bool), NotThere> {
        // Also so that no more than one app is in memory for this.
        let _changing = self.changing.lock().await;
        let live = self.apps.get(name).ok_or(NotThere::NoApp)?;
        let kept = self.store.versions(name).await.map_err(NotThere::Unknown)?;
        if kept.is_empty() {
            return Err(NotThere::NoApp);
        }
        let kept = kept.into_iter().find(|kept| kept.version == version);
        let kept = kept.ok_or(NotThere::NoVersion)?;
        let app = self.store.load(name, version).await;
        let app = app.map_err(NotThere::Unknown)?.ok_or(NotThere::NoVersion)?;
        Ok((kept, app, live.version == version))
    }

    /// The version that is asked for, or else the live one. If that does not run, it starts beside the live one and gets no requests but those of the
    /// caller. Nothing becomes live, and it gets none of the app's data: see [`Apps::start_to_test`]. So this refuses a live one that is still to start,
    /// which will have that data.
    pub async fn to_test(
        &self,
        name: &Name,
        version: Option<Version>,
    ) -> Result<Tested, NotTested> {
        if let Some(tested) = self.running(name, version)? {
            return Ok(tested);
        }
        let place = self.tests.clone().try_acquire_owned();
        let place = place.map_err(|_| NotTested::Busy)?;
        // So that no change comes between the two that this reads, and no other start takes the time of this one.
        let _changing = self.changing.lock().await;
        // It can have started meanwhile, or another one is live.
        if let Some(tested) = self.running(name, version)? {
            return Ok(tested);
        }
        let live = self.apps.get(name).ok_or(NotThere::NoApp)?.version;
        let version = version.unwrap_or(live);
        let is_live = version == live;
        let app = self.store.load(name, version).await;
        let app = app.map_err(NotThere::Unknown)?.ok_or(NotThere::NoVersion)?;
        let app = self.apps.start_to_test(Arc::new(app), version).await;
        let app = app.map_err(|problem| match problem {
            NotStarted::Database(_, error) => NotThere::Unknown(error).into(),
            NotStarted::App(not_serving) => {
                // The operator who asked gets only the reason. Goes on if nobody can read it.
                let _ = writeln!(io::stderr(), "{not_serving}");
                NotTested::DoesNotRun {
                    version,
                    is_live,
                    failure: not_serving.failure,
                }
            }
        })?;
        Ok(Tested {
            version,
            is_live,
            app: Arc::new(app),
            _place: Some(place),
        })
    }

    /// The live version, if it is the one that is asked for and runs. Fails if it is that one and has not started yet.
    fn running(&self, name: &Name, version: Option<Version>) -> Result<Option<Tested>, NotTested> {
        let live = self.apps.get(name).ok_or(NotThere::NoApp)?;
        if version.is_some_and(|version| version != live.version) {
            return Ok(None);
        }
        match live.state {
            State::Running(app) => Ok(Some(Tested {
                version: live.version,
                is_live: true,
                app,
                _place: None,
            })),
            State::Starting => Err(NotTested::Starting),
            State::Failed => Ok(None),
        }
    }

    /// The version that this server has as the live one, which the store need not agree with after [`NotStored::Unsure`], and those that are kept.
    /// `None` if there is no such app.
    pub async fn versions(
        &self,
        name: &Name,
    ) -> Result<Option<(Version, Vec<KeptVersion>)>, AnyError> {
        // So that no change comes between the two that this reads.
        let _changing = self.changing.lock().await;
        let Some(Live { version, .. }) = self.apps.get(name) else {
            return Ok(None);
        };
        let kept = self.store.versions(name).await?;
        // Without any, it was removed, and the store has not confirmed that.
        Ok((!kept.is_empty()).then_some((version, kept)))
    }

    /// `false` if there is none.
    pub async fn remove(&self, name: &Name) -> Result<bool, NotStored> {
        let _changing = self.changing.lock().await;
        self.store.remove(name).await?;
        let was_there = self.apps.remove(name).await;
        if was_there {
            self.apps.logs.remove(name);
        }
        Ok(was_there)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        pin::pin,
        sync::PoisonError,
        task::{Context, Waker},
        time::Duration,
    };

    use axum::{
        body::to_bytes,
        http::{Request, StatusCode},
    };
    use flate2::{Compression, write::GzEncoder};
    use hyper::service::Service;
    use hyper_util::service::TowerToHyperService;
    use serde_json::{Value, json};
    use tokio::{sync::Notify, time::timeout};

    use super::*;
    use crate::{
        api,
        app::{AppFiles, MAIN},
        kv_store::KvStore,
        services::Services,
        serving::Head,
    };

    /// A version that the store in memory has not.
    const MISSING: u32 = 9;
    /// One that does not start.
    const BROKEN: u32 = 8;

    fn version(number: u32) -> Version {
        Version::new(number).unwrap()
    }

    fn body() -> Body {
        Body::new(Arc::new(Semaphore::new(1 << 20)))
    }

    /// A catalogue in memory. Its changes change nothing, so that only [`Deployments`] keeps a late load from undoing them.
    #[derive(Default)]
    struct Kept {
        /// `None` if they cannot be read.
        names: Option<&'static [&'static str]>,
        /// The app whose load of its first version tells `loading`, and then waits for `release`.
        held: &'static str,
        loading: Notify,
        release: Notify,
        loaded: std::sync::Mutex<Vec<String>>,
        /// How [`Store::make_live`] and [`Store::save`] fail.
        failure: Option<fn(AnyError) -> NotStored>,
        /// To see what the server has when it keeps a version.
        apps: Option<Arc<Apps>>,
        /// For each version that was kept, with the one that was live in the server then.
        keeping: std::sync::Mutex<Vec<(u32, Option<u32>)>>,
    }

    impl Kept {
        fn keep(&self, name: &Name, kept: u32) -> Result<(), NotStored> {
            let live = self.apps.as_ref().and_then(|apps| apps.get(name));
            let live = live.map(|live| live.version.number());
            let keeping = self.keeping.lock();
            keeping
                .unwrap_or_else(PoisonError::into_inner)
                .push((kept, live));
            match self.failure {
                Some(failure) => Err(failure("the connection is lost".into())),
                None => Ok(()),
            }
        }
    }

    impl Store for Kept {
        async fn check(&self) -> Result<(), AnyError> {
            Ok(())
        }

        async fn save(&self, app: &App) -> Result<Version, NotStored> {
            self.keep(&app.name, 2)?;
            Ok(version(2))
        }

        async fn make_live(&self, name: &Name, kept: Version) -> Result<(), NotStored> {
            self.keep(name, kept.number())
        }

        async fn live(&self) -> Result<Vec<(Name, Version)>, AnyError> {
            let names = self.names.ok_or("the connection is lost")?.iter();
            names
                .map(|name| Ok((Name::new(name)?, Version::FIRST)))
                .collect()
        }

        /// Each is there, but `broken` cannot be loaded, and `gone` is not kept any more.
        async fn load(&self, name: &Name, kept: Version) -> Result<Option<App>, AnyError> {
            let name = name.to_string();
            let loaded = self.loaded.lock();
            loaded
                .unwrap_or_else(PoisonError::into_inner)
                .push(name.clone());
            if name == self.held && kept == Version::FIRST {
                self.loading.notify_one();
                self.release.notified().await;
            }
            let script = match kept.number() {
                MISSING => return Ok(None),
                BROKEN => br#"error("no")"#.to_vec(),
                number => script(&format!("kept {number}")),
            };
            match name.as_str() {
                "broken" => Err("the connection is lost".into()),
                "gone" => Ok(None),
                _ => Ok(Some(App::new(
                    Name::new(&name)?,
                    AppFiles::from(BTreeMap::from([(MAIN.to_owned(), script)])),
                )?)),
            }
        }

        async fn versions(&self, _: &Name) -> Result<Vec<KeptVersion>, AnyError> {
            Ok(vec![KeptVersion {
                version: version(3),
                deployed_at: String::new(),
                live_at: String::new(),
            }])
        }

        async fn remove(&self, _: &Name) -> Result<(), NotStored> {
            Ok(())
        }
    }

    fn script(answer: &str) -> Vec<u8> {
        let script =
            format!(r#"require("@lute/net/server").serve(function() return "{answer}" end)"#);
        script.into_bytes()
    }

    fn with_store(mut store: Kept) -> Arc<Deployments<Kept>> {
        let apps = Arc::new(Apps::new(1, 0, None, KvStore::in_memory()));
        store.apps = Some(apps.clone());
        Arc::new(Deployments::new(apps, store))
    }

    /// Returns once the load of `held` waits.
    async fn restoring(
        names: &'static [&'static str],
        held: &'static str,
    ) -> Arc<Deployments<Kept>> {
        let deployments = with_store(Kept {
            names: Some(names),
            held,
            ..Kept::default()
        });
        assert!(deployments.restore().await.is_ok());
        if !held.is_empty() {
            deployments.store.loading.notified().await;
        }
        deployments
    }

    /// Lets `change` arrive while a load waits, and then ends both.
    async fn during_a_load<T>(
        deployments: &Deployments<Kept>,
        change: impl Future<Output = T>,
    ) -> T {
        assert!(
            deployments.changing.try_lock().is_err(),
            "it loads without the lock"
        );
        let mut change = pin!(change);
        let first = change
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()));
        assert!(first.is_pending(), "the change does not wait");
        deployments.store.release.notify_one();
        change.await
    }

    async fn deploy(deployments: &Deployments<Kept>, name: &str) {
        let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        let script = script("deployed");
        let mut header = tar::Header::new_gnu();
        header.set_size(script.len() as u64);
        archive
            .append_data(&mut header, MAIN, script.as_slice())
            .unwrap();
        let mut body = body();
        body.add(&archive.into_inner().unwrap().finish().unwrap())
            .unwrap();
        let deployed = deployments.deploy(Name::new(name).unwrap(), body).await;
        assert!(deployed.is_ok_and(|deployed| deployed == version(2)));
    }

    async fn remove(deployments: &Deployments<Kept>, name: &str) {
        let removed = deployments.remove(&Name::new(name).unwrap()).await;
        assert!(matches!(removed, Ok(true)));
    }

    /// Once it has started.
    async fn state_of(deployments: &Deployments<Kept>, name: &str) -> Option<State> {
        let name = Name::new(name).unwrap();
        deployments.apps.once_started(&name).await
    }

    async fn answer_of(deployments: &Deployments<Kept>, name: &str) -> Vec<u8> {
        let Some(State::Running(app)) = state_of(deployments, name).await else {
            panic!("`{name}` does not run");
        };
        answer_from(&app).await
    }

    async fn answer_from(app: &RunningApp) -> Vec<u8> {
        let head = Head {
            method: "GET".to_owned(),
            path: "/".to_owned(),
            query: String::new(),
            headers: Vec::new(),
        };
        let answer = app.answer(head, body()).await;
        answer.ok().expect("no answer").body.content
    }

    async fn roll_back(deployments: &Deployments<Kept>, number: u32) -> Result<(), NotRolledBack> {
        let name = Name::new("shop").unwrap();
        deployments.roll_back(&name, version(number)).await
    }

    fn live_version(deployments: &Deployments<Kept>) -> Option<u32> {
        let live = deployments.apps.get(&Name::new("shop").unwrap());
        live.map(|live| live.version.number())
    }

    fn keeping(deployments: &Deployments<Kept>) -> Vec<(u32, Option<u32>)> {
        let keeping = deployments.store.keeping.lock();
        keeping.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn loaded(deployments: &Deployments<Kept>) -> Vec<String> {
        let loaded = deployments.store.loaded.lock();
        loaded.unwrap_or_else(PoisonError::into_inner).clone()
    }

    #[tokio::test]
    async fn an_app_that_cannot_be_loaded_or_is_gone_does_not_hold_up_the_next() {
        let deployments = restoring(&["broken", "gone", "shop"], "").await;
        assert_eq!(answer_of(&deployments, "shop").await, b"kept 1");
        let broken = state_of(&deployments, "broken").await;
        assert!(matches!(broken, Some(State::Failed)));
        assert!(state_of(&deployments, "gone").await.is_none());
    }

    #[tokio::test]
    async fn a_deployment_before_its_turn_is_not_overwritten() {
        let deployments = restoring(&["first", "shop", "last"], "first").await;
        during_a_load(&deployments, deploy(&deployments, "shop")).await;
        // The turn of `shop` is over then.
        state_of(&deployments, "last").await;
        assert_eq!(answer_of(&deployments, "shop").await, b"deployed");
        assert_eq!(loaded(&deployments), ["first", "last"]);
    }

    #[tokio::test]
    async fn an_app_removed_before_its_turn_does_not_come_back() {
        let deployments = restoring(&["first", "shop", "last"], "first").await;
        during_a_load(&deployments, remove(&deployments, "shop")).await;
        state_of(&deployments, "last").await;
        assert!(state_of(&deployments, "shop").await.is_none());
        assert_eq!(loaded(&deployments), ["first", "last"]);
    }

    #[tokio::test]
    async fn a_deployment_during_the_load_of_its_app_wins() {
        let deployments = restoring(&["shop", "last"], "shop").await;
        during_a_load(&deployments, deploy(&deployments, "shop")).await;
        state_of(&deployments, "last").await;
        assert_eq!(answer_of(&deployments, "shop").await, b"deployed");
    }

    #[tokio::test]
    async fn a_removal_during_the_load_of_its_app_wins() {
        let deployments = restoring(&["shop", "last"], "shop").await;
        during_a_load(&deployments, remove(&deployments, "shop")).await;
        state_of(&deployments, "last").await;
        assert!(state_of(&deployments, "shop").await.is_none());
    }

    #[tokio::test]
    async fn a_rollback_during_the_load_of_its_app_wins() {
        let deployments = restoring(&["shop", "last"], "shop").await;
        let rolled_back = during_a_load(&deployments, roll_back(&deployments, 3)).await;
        assert!(rolled_back.is_ok());
        state_of(&deployments, "last").await;
        assert_eq!(answer_of(&deployments, "shop").await, b"kept 3");
        assert_eq!(live_version(&deployments), Some(3));
    }

    #[tokio::test]
    async fn the_list_of_versions_waits_for_a_change() {
        let deployments = restoring(&["shop"], "shop").await;
        let shop = Name::new("shop").unwrap();
        let versions = during_a_load(&deployments, deployments.versions(&shop)).await;
        assert!(matches!(versions, Ok(Some((Version::FIRST, _)))));
    }

    #[tokio::test]
    async fn a_version_is_kept_once_it_has_started_and_before_it_is_live() {
        let deployments = restoring(&["shop"], "").await;
        answer_of(&deployments, "shop").await;
        deploy(&deployments, "shop").await;
        assert!(roll_back(&deployments, 1).await.is_ok());
        assert_eq!(keeping(&deployments), [(2, Some(1)), (1, Some(2))]);
        assert_eq!(live_version(&deployments), Some(1));
    }

    #[tokio::test]
    async fn a_version_that_is_missing_or_does_not_start_changes_nothing() {
        let deployments = restoring(&["shop"], "").await;
        answer_of(&deployments, "shop").await;
        let missing = roll_back(&deployments, MISSING).await;
        assert!(matches!(missing, Err(NotRolledBack::NoVersion)));
        let broken = roll_back(&deployments, BROKEN).await;
        assert!(matches!(
            broken,
            Err(NotRolledBack::NotDeployed(NotDeployed::DoesNotRun(_)))
        ));
        assert_eq!(keeping(&deployments), []);
        assert_eq!(answer_of(&deployments, "shop").await, b"kept 1");
        assert_eq!(live_version(&deployments), Some(1));
    }

    #[tokio::test]
    async fn a_version_that_the_store_may_not_have_kept_does_not_take_over() {
        for failure in [NotStored::Failed, NotStored::Unsure] {
            let deployments = with_store(Kept {
                names: Some(&["shop"]),
                failure: Some(failure),
                ..Kept::default()
            });
            assert!(deployments.restore().await.is_ok());
            answer_of(&deployments, "shop").await;
            let rolled_back = roll_back(&deployments, 3).await;
            assert!(matches!(
                rolled_back,
                Err(NotRolledBack::NotDeployed(NotDeployed::NotStored(_)))
            ));
            assert_eq!(keeping(&deployments), [(3, Some(1))]);
            assert_eq!(answer_of(&deployments, "shop").await, b"kept 1");
            // What operators see as live, whatever the store has.
            let versions = deployments.versions(&Name::new("shop").unwrap()).await;
            assert!(matches!(versions, Ok(Some((Version::FIRST, _)))));
        }
    }

    /// Of the version of `shop` that is live, once it has started.
    async fn services(deployments: &Deployments<Kept>) -> Arc<Services> {
        let state = state_of(deployments, "shop").await;
        state.and_then(|state| state.services()).unwrap()
    }

    #[tokio::test]
    async fn only_a_version_that_takes_over_or_a_removal_ends_the_services_before() {
        let deployments = restoring(&["shop"], "").await;
        let first = services(&deployments).await;
        assert!(roll_back(&deployments, BROKEN).await.is_err());
        assert!(!first.is_replaced());
        deploy(&deployments, "shop").await;
        assert!(first.is_replaced());
        let second = services(&deployments).await;
        assert!(!second.is_replaced());
        assert!(roll_back(&deployments, 1).await.is_ok());
        assert!(second.is_replaced());
        // The one before does not come back with a rollback. The version starts anew.
        let third = services(&deployments).await;
        assert!(!third.is_replaced() && first.is_replaced());
        remove(&deployments, "shop").await;
        assert!(third.is_replaced());

        let failing = with_store(Kept {
            names: Some(&["shop"]),
            failure: Some(NotStored::Failed),
            ..Kept::default()
        });
        assert!(failing.restore().await.is_ok());
        let live = services(&failing).await;
        assert!(roll_back(&failing, 3).await.is_err());
        assert!(!live.is_replaced());
        assert!(Arc::ptr_eq(&live, &services(&failing).await));
    }

    async fn to_test(deployments: &Deployments<Kept>, number: u32) -> Result<Tested, NotTested> {
        let name = Name::new("shop").unwrap();
        deployments.to_test(&name, Version::new(number)).await
    }

    #[tokio::test]
    async fn a_version_can_be_tested_without_going_live() {
        let deployments = restoring(&["shop"], "").await;
        let live = services(&deployments).await;
        let tested = to_test(&deployments, 3).await.ok().unwrap();
        assert!(!tested.is_live);
        assert_eq!(answer_from(&tested.app).await, b"kept 3");
        // Only one has room, and the live one needs none.
        assert!(matches!(
            to_test(&deployments, 4).await,
            Err(NotTested::Busy)
        ));
        let of_live = to_test(&deployments, 1).await.ok().unwrap();
        assert!(of_live.is_live && Arc::ptr_eq(&of_live.app.services, &live));
        drop(tested);
        assert!(to_test(&deployments, 4).await.is_ok());

        assert_eq!(answer_of(&deployments, "shop").await, b"kept 1");
        assert_eq!(live_version(&deployments), Some(1));
        assert!(!live.is_replaced());
        assert_eq!(keeping(&deployments), []);
    }

    #[tokio::test]
    async fn a_version_that_cannot_be_tested_changes_nothing() {
        let deployments = restoring(&["shop"], "").await;
        answer_of(&deployments, "shop").await;
        let broken = to_test(&deployments, BROKEN).await;
        let Err(NotTested::DoesNotRun { failure, .. }) = broken else {
            panic!("it runs");
        };
        assert_eq!(failure.view()["reason"], "script_error");
        let missing = to_test(&deployments, MISSING).await;
        assert!(matches!(
            missing,
            Err(NotTested::NotThere(NotThere::NoVersion))
        ));
        let other = Name::new("blog").unwrap();
        let other = deployments.to_test(&other, None).await;
        assert!(matches!(other, Err(NotTested::NotThere(NotThere::NoApp))));
        // Neither keeps its place.
        assert!(to_test(&deployments, 3).await.is_ok());
        assert_eq!(live_version(&deployments), Some(1));
        assert!(problem_of(&deployments).is_none());
    }

    #[tokio::test]
    async fn a_live_version_runs_in_isolation_only_once_it_has_failed() {
        // As between the turns of two other apps: nothing holds `changing`.
        let deployments = with_store(Kept::default());
        let shop = Name::new("shop").unwrap();
        let set = |state| deployments.apps.set(shop.clone(), Version::FIRST, state);
        set(State::Starting);
        let other = to_test(&deployments, 3).await.ok().unwrap();
        assert!(!other.is_live);
        // The one place for tests is taken, but that is not the reason.
        for wanted in [None, Some(Version::FIRST)] {
            let tested = deployments.to_test(&shop, wanted).await;
            assert!(matches!(tested, Err(NotTested::Starting)), "{wanted:?}");
        }
        drop(other);
        assert_eq!(loaded(&deployments), ["shop"]);

        set(State::Failed);
        for wanted in [None, Some(Version::FIRST)] {
            let tested = deployments.to_test(&shop, wanted).await.ok().unwrap();
            assert!(tested.is_live, "{wanted:?}");
            assert_eq!(answer_from(&tested.app).await, b"kept 1");
        }
    }

    #[tokio::test]
    async fn a_test_request_to_a_live_version_that_has_not_started_gets_503_at_once() {
        let deployments = restoring(&["first", "shop"], "first").await;
        let router = api::router(deployments.clone(), "token".to_owned());
        let service = TowerToHyperService::new(router);
        for body in ["{}", r#"{"version":1}"#] {
            let request = Request::post("/api/apps/shop/invoke")
                .header("authorization", "Bearer token")
                .body(axum::body::Body::from(body))
                .unwrap();
            // The load of `first` holds `changing` all the time.
            let answer = timeout(Duration::from_secs(5), service.call(request)).await;
            let answer = answer.expect("it waits for the lock").unwrap();
            assert_eq!(answer.status(), StatusCode::SERVICE_UNAVAILABLE, "{body}");
            let answer = to_bytes(answer.into_body(), 1 << 10).await.unwrap();
            let answer: Value = serde_json::from_slice(&answer).unwrap();
            let expected = json!({ "error": "the app has not started yet: send it again later" });
            assert_eq!(answer, expected, "{body}");
        }

        deployments.store.release.notify_one();
        let live = services(&deployments).await;
        let shop = Name::new("shop").unwrap();
        for wanted in [None, Some(Version::FIRST)] {
            let tested = deployments.to_test(&shop, wanted).await.ok().unwrap();
            assert!(tested.is_live && Arc::ptr_eq(&tested.app.services, &live));
        }
    }

    fn problem_of(deployments: &Deployments<Kept>) -> Option<Value> {
        let problem = deployments.apps.logs.problem(&Name::new("shop").unwrap());
        problem.map(|problem| problem.view())
    }

    #[tokio::test]
    async fn a_failed_change_is_a_problem_until_the_next_one() {
        let deployments = with_store(Kept::default());
        let shop = Name::new("shop").unwrap();
        // No archive, and no such app yet.
        assert!(deployments.deploy(shop.clone(), body()).await.is_err());
        let problem = problem_of(&deployments).unwrap();
        assert_eq!(problem["event"], "deployment_failed");
        assert_eq!(problem["reason"], "invalid_app");
        assert_eq!(problem["version"], Value::Null);

        deploy(&deployments, "shop").await;
        assert!(problem_of(&deployments).is_none());
        assert!(roll_back(&deployments, BROKEN).await.is_err());
        let problem = problem_of(&deployments).unwrap();
        assert_eq!(problem["event"], "rollback_failed");
        assert_eq!(problem["version"], BROKEN);
        let expected = json!({ "file": MAIN, "line": 1 });
        assert_eq!(problem["location"], expected);
        assert!(roll_back(&deployments, 1).await.is_ok());
        assert!(problem_of(&deployments).is_none());

        remove(&deployments, "shop").await;
        assert!(deployments.apps.logs.read(&shop, 1).is_none());
    }

    #[tokio::test]
    async fn only_names_that_cannot_be_read_stop_the_start() {
        let unreadable = with_store(Kept::default());
        assert!(unreadable.restore().await.is_err());
        let empty = restoring(&[], "").await;
        assert!(empty.apps.list().is_empty());
    }
}
