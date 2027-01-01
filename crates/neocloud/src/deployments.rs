//! What operators do with apps. It keeps them in a [`Store`], so that they are there again after a restart.

mod releases;

use std::{
    collections::BTreeMap,
    future::Future,
    io::{self, Write},
    sync::Arc,
};

use tokio::{
    sync::{Mutex, OwnedSemaphorePermit, Semaphore},
    task::spawn_blocking,
};

pub use releases::{NotReleased, Promotion, SourceChange};

use crate::{
    access::AccessChange,
    app::{App, Name, Version},
    apps::{AnyError, Apps, Live, NotStarted, Revision, State},
    body::Body,
    feed::{self, Feed},
    github::Source,
    logs::{Event, Failure, Reason},
    policy::{Change, Policy, PolicyError, Report, SecretKey},
    running::{NotServing, RunningApp},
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

/// The release that a version was deployed from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeptRelease {
    pub source: Source,
    pub tag: String,
    /// Of its archive. `None` for a version from before this was kept.
    pub sha256: Option<String>,
}

impl KeptRelease {
    /// Its tag and digest, as [`Feed::rolled_back`] takes them. `None` for another source, where the same tag means something else.
    pub fn within(&self, source: &Source) -> Option<(&str, Option<&str>)> {
        (self.source == *source).then_some((self.tag.as_str(), self.sha256.as_deref()))
    }
}

/// With the archive of the candidate, if there is one.
type KeptFeed = (Feed, Option<Vec<u8>>);

/// Where deployed apps are kept, with their versions. Each change is made as a whole or not at all, and none takes for ever.
///
/// A change that gets a policy was decided with it. It fails and changes nothing if the app's policy is another one by now: see [`Policy::stamp`].
pub trait Store: Send + Sync + 'static {
    /// Fails if it does not answer now.
    fn check(&self) -> impl Future<Output = Result<(), AnyError>> + Send;
    /// As a new version of the app, which is the live one from now on. Of those before, only the ones that were live last stay. `policy` takes the place of
    /// the app's earlier one. `release` has the feed once this version is live, which has no candidate, with the source and the tag that the version is from.
    /// Without it, an operator has sent the version, and a feed that the app has is paused.
    fn save(
        &self,
        app: &App,
        policy: &Policy,
        release: Option<(&Feed, &Source, &str)>,
    ) -> impl Future<Output = Result<Version, NotStored>> + Send;
    /// Makes a version that is kept the live one, and pauses a feed that the app has. `app` is that version. Fails if the version is not there.
    /// If the feed refuses the release of that version, the error in [`NotStored::Failed`] is its [`crate::feed::Refusal`].
    fn make_live(
        &self,
        app: &App,
        version: Version,
        policy: &Policy,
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
    /// `None` if the version is not from a release, or not there. Waits for a change before, as [`Self::policy`] does.
    fn version_release(
        &self,
        name: &Name,
        version: Version,
    ) -> impl Future<Output = Result<Option<KeptRelease>, AnyError>> + Send;
    /// `None` if the app has none, as one that was deployed before there were any. Waits for a change before that is still going on, even if that was
    /// [`NotStored::Unsure`].
    fn policy(&self, name: &Name) -> impl Future<Output = Result<Option<Policy>, AnyError>> + Send;
    /// Of an app that is kept. `policy` is the current one afterwards, so that the next change can go on from it.
    fn put_policy(
        &self,
        name: &Name,
        policy: &mut Policy,
    ) -> impl Future<Output = Result<(), NotStored>> + Send;
    /// Where the releases of an app come from, with the archive of the candidate if there is one. `None` if the app follows none.
    fn feed(&self, name: &Name) -> impl Future<Output = Result<Option<KeptFeed>, AnyError>> + Send;
    /// `archive` takes the place of the one before, and is there exactly if `feed` has a candidate. The app need not have a version yet.
    fn put_feed(
        &self,
        name: &Name,
        feed: &Feed,
        archive: Option<&[u8]>,
    ) -> impl Future<Output = Result<(), NotStored>> + Send;
    /// All its versions, its policy and its feed. Nothing happens if there is none. Gives whether there was a feed.
    fn remove(&self, name: &Name) -> impl Future<Output = Result<bool, NotStored>> + Send;
}

/// For each app that runs, the revision of the policy that it has started with.
type Revisions = BTreeMap<Name, u64>;

pub struct Deployments<S> {
    pub apps: Arc<Apps>,
    store: S,
    /// For the secrets of apps.
    key: Option<SecretKey>,
    /// Held by each change, so that the store and the running apps get changes in the same order.
    changing: Mutex<Revisions>,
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
    /// It is the live one, which [`Deployments::to_test_apart`] never takes.
    Live,
    /// It is not the live one, which is all that [`Deployments::to_test_seen`] takes.
    NotLive,
    /// The operator has not granted all that this version requests, or the live one cannot get its settings.
    NotAllowed(PolicyError),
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
    DoesNotRun(NotServing),
    /// The operator has not granted all that it requests, or its secrets cannot be read.
    NotAllowed(PolicyError),
    NotStored(NotStored),
}

impl NotDeployed {
    /// For the log of the server. What is wrong with an app already has its name.
    fn describe(&self, name: &Name) -> String {
        match self {
            Self::DoesNotRun(not_serving) => not_serving.to_string(),
            Self::NotAllowed(problem) => format!("{name}: {problem}"),
            Self::NotStored(NotStored::Failed(error) | NotStored::Unsure(error)) => {
                format!("{name}: {error}")
            }
        }
    }

    /// What operators may read of it in the logs of the app.
    fn failure(&self) -> Failure {
        match self {
            Self::DoesNotRun(not_serving) => not_serving.failure.clone(),
            // `GET /api/apps/{app}/access` says what is missing.
            Self::NotAllowed(_) => Reason::NotAllowed.into(),
            Self::NotStored(NotStored::Failed(error)) => {
                match error.downcast_ref::<feed::Refusal>() {
                    Some(feed::Refusal::TagReplaced) => Reason::TagReplaced.into(),
                    _ => Reason::Database.into(),
                }
            }
            Self::NotStored(NotStored::Unsure(_)) => Reason::Unconfirmed.into(),
        }
    }
}

pub enum NotCreated {
    /// Something is kept under this name. Nothing has changed.
    Taken,
    NotDeployed(NotDeployed),
}

pub enum NotReplaced {
    /// The app is gone, or is not as it was seen any more. Nothing has changed.
    Changed,
    NotDeployed(NotDeployed),
}

impl From<NotDeployed> for NotReplaced {
    fn from(problem: NotDeployed) -> Self {
        Self::NotDeployed(problem)
    }
}

/// Why nothing came of what was only for the app as it was seen.
pub enum NotMade<E> {
    /// The app is gone, or is not as it was seen any more. Nothing has changed.
    Changed,
    Failed(E),
}

impl<E> NotMade<E> {
    pub fn map<F>(self, map: impl FnOnce(E) -> F) -> NotMade<F> {
        match self {
            Self::Changed => NotMade::Changed,
            Self::Failed(problem) => NotMade::Failed(map(problem)),
        }
    }
}

impl<E> From<E> for NotMade<E> {
    fn from(problem: E) -> Self {
        Self::Failed(problem)
    }
}

/// What the live version of an app requests and gets.
pub struct Review {
    pub version: Version,
    pub state: State,
    /// Of the app as it is with this.
    pub revision: Revision,
    pub report: Report,
    /// Why the app does not run, or would not start again.
    pub problem: Option<NotDeployed>,
}

pub enum NotReviewed {
    NoApp,
    /// Nothing has changed.
    Refused(PolicyError),
    NotStored(NotStored),
}

pub enum NotRolledBack {
    NoApp,
    NoVersion,
    /// It is there, but did not get to be the live one.
    NotDeployed(NotDeployed),
}

impl<S: Store> Deployments<S> {
    /// Without `key`, no app can have secrets.
    pub fn new(apps: Arc<Apps>, store: S, key: Option<SecretKey>) -> Self {
        Self {
            apps,
            store,
            key,
            changing: Mutex::default(),
            tests: Arc::new(Semaphore::new(MOST_TESTS)),
        }
    }

    /// `None` if there is no such app. It stays only while the caller holds `changing`.
    fn revision(&self, name: &Name) -> Option<Revision> {
        self.apps.get(name).map(|live| live.revision)
    }

    /// Whether the app is there and still has the revision `seen`. A change that depends on this needs it while it holds `changing`.
    pub fn is_seen(&self, name: &Name, seen: Revision) -> bool {
        self.revision(name) == Some(seen)
    }

    /// The store can have made the change then, so that what was seen before may be old.
    fn renew_if_unsure(&self, name: &Name, problem: &NotStored) {
        if matches!(problem, NotStored::Unsure(_)) {
            self.apps.renew_revision(name);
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
        let mut revisions = self.changing.lock().await;
        let Some(Live {
            version,
            state: State::Starting,
            ..
        }) = self.apps.get(&name)
        else {
            // An operator was faster.
            return;
        };
        let started = match self.store.load(&name, version).await {
            Ok(Some(app)) => match self.policy_with(&app).await {
                Ok(policy) => self.start(&app, &policy).await,
                Err(problem) => Err(NotDeployed::NotStored(problem)),
            },
            Ok(None) => {
                self.apps.remove(&name).await;
                self.apps.logs.remove(&name);
                return;
            }
            Err(error) => Err(NotDeployed::NotStored(NotStored::Failed(error))),
        };
        self.restarted(&mut revisions, &name, version, started)
            .await;
    }

    /// Starts `app` with what `policy` gives it. That is only in a copy, so that no value of an operator gets into the files that are kept.
    async fn start(&self, app: &App, policy: &Policy) -> Result<(State, u64), NotDeployed> {
        let mut prepared = app.clone();
        policy
            .prepare(&mut prepared, self.key.as_ref())
            .map_err(NotDeployed::NotAllowed)?;
        // So that it also has what the app says while it starts.
        self.apps.logs.open(&app.name);
        let started = self.apps.start(Arc::new(prepared)).await;
        let state = started.map_err(|problem| match problem {
            // Without the text of the app, if that has values of an operator.
            NotStarted::App(not_serving) => NotDeployed::DoesNotRun(not_serving),
            NotStarted::Database(_, error) => NotDeployed::NotStored(NotStored::Failed(error)),
        })?;
        Ok((state, policy.revision()))
    }

    /// Takes over what [`Self::start`] gave for the live version. After a failure, the app answers no more, also if it did before.
    async fn restarted(
        &self,
        revisions: &mut Revisions,
        name: &Name,
        version: Version,
        started: Result<(State, u64), NotDeployed>,
    ) -> Option<NotDeployed> {
        let (state, event, problem) = match started {
            Ok((state, revision)) => {
                revisions.insert(name.clone(), revision);
                (state, Event::Started, None)
            }
            Err(problem) => {
                revisions.remove(name);
                // Goes on if nobody can read it.
                let _ = writeln!(io::stderr(), "{}", problem.describe(name));
                (State::Failed, Event::StartFailed, Some(problem))
            }
        };
        self.apps.activate(name.clone(), version, state).await;
        let failure = problem.as_ref().map(NotDeployed::failure);
        self.apps.logs.change(name, Some(version), event, failure);
        problem
    }

    /// The policy of an app whose live version is `live`. One from before there were policies keeps what it has, and gets no more with a later version.
    async fn policy_with(&self, live: &App) -> Result<Policy, NotStored> {
        let kept = self.store.policy(&live.name).await;
        if let Some(policy) = kept.map_err(NotStored::Failed)? {
            return Ok(policy);
        }
        let mut policy = Policy::new(live.name.clone());
        let admitted = policy.admit(live, Change::FirstManual);
        admitted.map_err(|problem| NotStored::Failed(problem.into()))?;
        self.store.put_policy(&live.name, &mut policy).await?;
        Ok(policy)
    }

    /// For a change of version, which must not decide what the app had before. `None` if there is no such app.
    async fn policy_before(&self, name: &Name) -> Result<Option<Policy>, NotStored> {
        let kept = self.store.policy(name).await;
        if let Some(policy) = kept.map_err(NotStored::Failed)? {
            return Ok(Some(policy));
        }
        let Some(Live { version, .. }) = self.apps.get(name) else {
            return Ok(None);
        };
        let live = self.store.load(name, version).await;
        match live.map_err(NotStored::Failed)? {
            Some(live) => self.policy_with(&live).await.map(Some),
            None => Ok(None),
        }
    }

    /// Returns once the app gets the requests for its URL. `archive` is the one of [`App::from_archive`]. Only an app that is new gets all that it requests.
    pub async fn deploy(&self, name: Name, archive: Body) -> Result<Version, NotDeployed> {
        // While others wait here, they hold no more than their archives, which have a limit.
        let mut revisions = self.changing.lock().await;
        self.deploy_now(&mut revisions, name, archive).await
    }

    /// Like [`Self::deploy`], but only if nothing has this name once it is the turn of this change. So it never replaces an app, and never gets the grants,
    /// settings or source of another one.
    pub async fn create(&self, name: Name, archive: Body) -> Result<Version, NotCreated> {
        // Held from the check to the end, so that no other change can take the name in between.
        let mut revisions = self.changing.lock().await;
        match self.is_taken(&name).await {
            Ok(false) => {}
            // The logs are those of the app that has the name, which has no problem.
            Ok(true) => return Err(NotCreated::Taken),
            Err(error) => {
                let problem = NotDeployed::NotStored(NotStored::Failed(error));
                self.note_failure(&name, None, problem.failure());
                return Err(NotCreated::NotDeployed(problem));
            }
        }
        let deployed = self.deploy_now(&mut revisions, name, archive).await;
        deployed.map_err(NotCreated::NotDeployed)
    }

    /// Like [`Self::deploy`], but only in place of the live version that has the revision `seen` once it is the turn of this change. So it is never the first
    /// deployment of an app, which would get all that it requests.
    pub async fn replace(
        &self,
        name: Name,
        seen: Revision,
        archive: Body,
    ) -> Result<Version, NotReplaced> {
        // Held from the check to the end, so that no other change can come in between.
        let mut revisions = self.changing.lock().await;
        let live = self.apps.get(&name);
        if live.is_none_or(|live| live.revision != seen) {
            return Err(NotReplaced::Changed);
        }
        let replaced = self.unpack_and_replace(&mut revisions, name.clone(), archive);
        let replaced = replaced.await;
        // That it has changed is no problem of the app that has the name.
        if let Err(NotReplaced::NotDeployed(problem)) = &replaced {
            self.note_failure(&name, None, problem.failure());
        }
        replaced
    }

    /// The caller holds `changing`, which has `revisions`.
    async fn unpack_and_replace(
        &self,
        revisions: &mut Revisions,
        name: Name,
        archive: Body,
    ) -> Result<Version, NotReplaced> {
        let app = unpack(name, archive).await?;
        let policy = self.policy_before(&app.name).await;
        let policy = policy.map_err(NotDeployed::NotStored)?;
        // Without one, the store has removed the app and not confirmed that, so this server still has it. What it was granted is gone.
        let policy = policy.ok_or(NotReplaced::Changed)?;
        let replaced = self.take_over(revisions, app, &policy, None, None).await;
        replaced.map_err(NotReplaced::NotDeployed)
    }

    /// Also by an app that only has a source, and by one that only the store has after [`NotStored::Unsure`]: each version there has a policy. The caller
    /// holds `changing`.
    async fn is_taken(&self, name: &Name) -> Result<bool, AnyError> {
        Ok(self.apps.get(name).is_some()
            || self.store.policy(name).await?.is_some()
            || self.store.feed(name).await?.is_some())
    }

    /// The caller holds `changing`, which has `revisions`.
    async fn deploy_now(
        &self,
        revisions: &mut Revisions,
        name: Name,
        archive: Body,
    ) -> Result<Version, NotDeployed> {
        let deployed = self.unpack_and_deploy(revisions, name.clone(), archive);
        let deployed = deployed.await;
        if let Err(problem) = &deployed {
            self.note_failure(&name, None, problem.failure());
        }
        deployed
    }

    async fn unpack_and_deploy(
        &self,
        revisions: &mut Revisions,
        name: Name,
        archive: Body,
    ) -> Result<Version, NotDeployed> {
        let app = unpack(name, archive).await?;
        let policy = self.policy_before(&app.name).await;
        let policy = match policy.map_err(NotDeployed::NotStored)? {
            Some(policy) => policy,
            None => {
                let mut policy = Policy::new(app.name.clone());
                let admitted = policy.admit(&app, Change::FirstManual);
                admitted.map_err(NotDeployed::NotAllowed)?;
                policy
            }
        };
        self.take_over(revisions, app, &policy, None, None).await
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
        let mut revisions = self.changing.lock().await;
        self.roll_back_now(&mut revisions, name, version).await
    }

    /// Like [`Self::roll_back`], but only if the app has the revision `seen` once it is the turn of this change.
    pub async fn roll_back_seen(
        &self,
        name: &Name,
        seen: Revision,
        version: Version,
    ) -> Result<(), NotMade<NotRolledBack>> {
        let mut revisions = self.changing.lock().await;
        if !self.is_seen(name, seen) {
            return Err(NotMade::Changed);
        }
        let rolled_back = self.roll_back_now(&mut revisions, name, version).await;
        rolled_back.map_err(NotMade::Failed)
    }

    /// The caller holds `changing`, which has `revisions`.
    async fn roll_back_now(
        &self,
        revisions: &mut Revisions,
        name: &Name,
        version: Version,
    ) -> Result<(), NotRolledBack> {
        let rolled_back = self.load_and_roll_back(revisions, name, version).await;
        if let Err(NotRolledBack::NotDeployed(problem)) = &rolled_back {
            self.note_failure(name, Some(version), problem.failure());
        }
        rolled_back
    }

    async fn load_and_roll_back(
        &self,
        revisions: &mut Revisions,
        name: &Name,
        version: Version,
    ) -> Result<(), NotRolledBack> {
        if self.apps.get(name).is_none() {
            return Err(NotRolledBack::NoApp);
        }
        let not_stored = |problem| NotRolledBack::NotDeployed(NotDeployed::NotStored(problem));
        // The start of a version can change the data of the app, which no refusal by the store undoes.
        self.check_rollback(name, version)
            .await
            .map_err(not_stored)?;
        let app = self.store.load(name, version).await;
        let app = app.map_err(|error| not_stored(NotStored::Failed(error)))?;
        let app = app.ok_or(NotRolledBack::NoVersion)?;
        let policy = self.policy_before(name).await.map_err(not_stored)?;
        // Without one, it gets nothing.
        let policy = policy.unwrap_or_else(|| Policy::new(name.clone()));
        let taken_over = self
            .take_over(revisions, app, &policy, Some(version), None)
            .await;
        taken_over.map_err(NotRolledBack::NotDeployed)?;
        Ok(())
    }

    /// Starts `app`, keeps it as the live version, and only then gives it the requests, so that a failure leaves the one before. `kept` is its version if
    /// the store has it already, and `release` is as for [`Store::save`]. The caller holds `changing`, which has `revisions`, and notes a failure.
    async fn take_over(
        &self,
        revisions: &mut Revisions,
        app: App,
        policy: &Policy,
        kept: Option<Version>,
        release: Option<(&Feed, &Source, &str)>,
    ) -> Result<Version, NotDeployed> {
        let (started, revision) = self.start(&app, policy).await?;
        let version = match kept {
            Some(version) => {
                let made = self.store.make_live(&app, version, policy).await;
                made.map(|()| version)
            }
            None => self.store.save(&app, policy, release).await,
        };
        let version = version.map_err(|problem| {
            self.renew_if_unsure(&app.name, &problem);
            NotDeployed::NotStored(problem)
        })?;
        // Every return before this drops what the new version has published.
        let name = app.name.clone();
        revisions.insert(name.clone(), revision);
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
    /// which will have that data. What starts for a test needs the same grants as if it were live, but never gets a value of an operator.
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
        self.start_apart(name, version, version == live, place)
            .await
    }

    /// Like [`Self::to_test`], but only with the live version, and only if the app has the revision `seen`. `version` can name that version too.
    pub async fn to_test_seen(
        &self,
        name: &Name,
        seen: Revision,
        version: Option<Version>,
    ) -> Result<Tested, NotMade<NotTested>> {
        if let Some(tested) = self.running_seen(name, seen, version)? {
            return Ok(tested);
        }
        let place = self.tests.clone().try_acquire_owned();
        let place = place.map_err(|_| NotTested::Busy)?;
        let _changing = self.changing.lock().await;
        // It can have changed meanwhile.
        if let Some(tested) = self.running_seen(name, seen, version)? {
            return Ok(tested);
        }
        let Some(Live { version, .. }) = self.apps.get(name) else {
            return Err(NotMade::Changed);
        };
        Ok(self.start_apart(name, version, true, place).await?)
    }

    /// Like [`Self::running`]. The revision and the app that runs are of the same moment, so this needs no lock.
    fn running_seen(
        &self,
        name: &Name,
        seen: Revision,
        version: Option<Version>,
    ) -> Result<Option<Tested>, NotMade<NotTested>> {
        let live = self.apps.get(name).filter(|live| live.revision == seen);
        let Some(live) = live else {
            return Err(NotMade::Changed);
        };
        if version.is_some_and(|version| version != live.version) {
            return Err(NotMade::Failed(NotTested::NotLive));
        }
        Ok(running_of(live)?)
    }

    /// Like [`Self::to_test`], but never with the live version, whatever its state is. What it gives is an instance of its own, which stays apart from the
    /// data of the app even if that version goes live during the test.
    pub async fn to_test_apart(&self, name: &Name, version: Version) -> Result<Tested, NotTested> {
        self.refuse_live(name, version)?;
        let place = self.tests.clone().try_acquire_owned();
        let place = place.map_err(|_| NotTested::Busy)?;
        let _changing = self.changing.lock().await;
        // It can have gone live meanwhile.
        self.refuse_live(name, version)?;
        self.start_apart(name, version, false, place).await
    }

    fn refuse_live(&self, name: &Name, version: Version) -> Result<(), NotTested> {
        let live = self.apps.get(name).ok_or(NotThere::NoApp)?;
        if live.version == version {
            return Err(NotTested::Live);
        }
        Ok(())
    }

    /// Starts a version beside the live one, only for a test. The caller holds `changing`.
    async fn start_apart(
        &self,
        name: &Name,
        version: Version,
        is_live: bool,
        place: OwnedSemaphorePermit,
    ) -> Result<Tested, NotTested> {
        let policy = self.policy_before(name).await.map_err(|problem| {
            let (NotStored::Failed(error) | NotStored::Unsure(error)) = problem;
            NotThere::Unknown(error)
        })?;
        let policy = policy.ok_or(NotThere::NoApp)?;
        let app = self.store.load(name, version).await;
        let app = app.map_err(NotThere::Unknown)?.ok_or(NotThere::NoVersion)?;
        self.check_to_test(&app, &policy, is_live)
            .map_err(NotTested::NotAllowed)?;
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

    /// Changes nothing in `app`, so that it has no value of an operator.
    fn check_to_test(&self, app: &App, policy: &Policy, is_live: bool) -> Result<(), PolicyError> {
        let unmet = policy.report(app, None)?.unmet;
        if !unmet.is_empty() {
            return Err(PolicyError::NotGranted(unmet));
        }
        if is_live {
            // If this keeps it from running, a test is no way around that.
            policy.prepare(&mut app.clone(), self.key.as_ref())?;
        }
        Ok(())
    }

    /// The live version, if it is the one that is asked for and runs. Fails if it is that one and has not started yet.
    fn running(&self, name: &Name, version: Option<Version>) -> Result<Option<Tested>, NotTested> {
        let live = self.apps.get(name).ok_or(NotThere::NoApp)?;
        if version.is_some_and(|version| version != live.version) {
            return Ok(None);
        }
        running_of(live)
    }

    /// What the live version requests and gets, and whether it could start with that.
    pub async fn review_access(&self, name: &Name) -> Result<Review, NotReviewed> {
        let revisions = self.changing.lock().await;
        let (mut app, policy) = self.load_live(name).await?;
        let mut review = self.review(&revisions, &app, &policy)?;
        let prepared = policy.prepare(&mut app, self.key.as_ref());
        review.problem = prepared.err().map(NotDeployed::NotAllowed);
        Ok(review)
    }

    /// Keeps the change, and then starts the live version again with it. If that fails, the app stops: it must not go on with what was withdrawn. The
    /// caller does not drop this before its end.
    pub async fn change_access(
        &self,
        name: &Name,
        change: &AccessChange,
    ) -> Result<Review, NotReviewed> {
        let mut revisions = self.changing.lock().await;
        self.change_access_now(&mut revisions, name, change).await
    }

    /// Like [`Self::change_access`], but only if the app has the revision `seen` once it is the turn of this change.
    pub async fn change_access_seen(
        &self,
        name: &Name,
        seen: Revision,
        change: &AccessChange,
    ) -> Result<Review, NotMade<NotReviewed>> {
        let mut revisions = self.changing.lock().await;
        if !self.is_seen(name, seen) {
            return Err(NotMade::Changed);
        }
        let review = self.change_access_now(&mut revisions, name, change).await;
        review.map_err(|problem| match problem {
            // Only the store has removed it, and has not confirmed that.
            NotReviewed::NoApp => NotMade::Changed,
            problem => NotMade::Failed(problem),
        })
    }

    /// The caller holds `changing`, which has `revisions`.
    async fn change_access_now(
        &self,
        revisions: &mut Revisions,
        name: &Name,
        change: &AccessChange,
    ) -> Result<Review, NotReviewed> {
        let (app, before) = self.load_live(name).await?;
        let mut policy = before.clone();
        change
            .apply(&mut policy, self.key.as_ref())
            .map_err(NotReviewed::Refused)?;
        if policy.revision() != before.revision() {
            let put = self.store.put_policy(name, &mut policy).await;
            put.map_err(|problem| {
                self.renew_if_unsure(name, &problem);
                NotReviewed::NotStored(problem)
            })?;
        }
        let mut problem = None;
        // Only an app that runs has a revision. If it has this one already, there is nothing new for it.
        if revisions.get(name) != Some(&policy.revision()) {
            let version = self.apps.get(name).ok_or(NotReviewed::NoApp)?.version;
            let started = self.start(&app, &policy).await;
            problem = self.restarted(revisions, name, version, started).await;
        }
        let mut review = self.review(revisions, &app, &policy)?;
        review.problem = problem;
        Ok(review)
    }

    /// The live version as it was deployed, with the policy of the app.
    async fn load_live(&self, name: &Name) -> Result<(App, Policy), NotReviewed> {
        let version = self.apps.get(name).ok_or(NotReviewed::NoApp)?.version;
        let app = self.store.load(name, version).await;
        let app = app.map_err(|error| NotReviewed::NotStored(NotStored::Failed(error)))?;
        let app = app.ok_or(NotReviewed::NoApp)?;
        let policy = self.policy_with(&app).await;
        Ok((app, policy.map_err(NotReviewed::NotStored)?))
    }

    fn review(
        &self,
        revisions: &Revisions,
        app: &App,
        policy: &Policy,
    ) -> Result<Review, NotReviewed> {
        let live = self.apps.get(&app.name).ok_or(NotReviewed::NoApp)?;
        let report = policy.report(app, revisions.get(&app.name).copied());
        Ok(Review {
            version: live.version,
            state: live.state,
            revision: live.revision,
            report: report.map_err(NotReviewed::Refused)?,
            problem: None,
        })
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

    /// `false` if there is none. An app that only has a source, and no version yet, is there too.
    pub async fn remove(&self, name: &Name) -> Result<bool, NotStored> {
        let mut revisions = self.changing.lock().await;
        self.remove_now(&mut revisions, name).await
    }

    /// Like [`Self::remove`], but only if the app has the revision `seen` once it is the turn of this change.
    pub async fn remove_seen(&self, name: &Name, seen: Revision) -> Result<(), NotMade<NotStored>> {
        let mut revisions = self.changing.lock().await;
        if !self.is_seen(name, seen) {
            return Err(NotMade::Changed);
        }
        self.remove_now(&mut revisions, name).await?;
        Ok(())
    }

    /// The caller holds `changing`, which has `revisions`.
    async fn remove_now(&self, revisions: &mut Revisions, name: &Name) -> Result<bool, NotStored> {
        let had_feed = self.store.remove(name).await?;
        revisions.remove(name);
        let was_there = self.apps.remove(name).await || had_feed;
        if was_there {
            self.apps.logs.remove(name);
        }
        Ok(was_there)
    }
}

/// `None` if it has failed. Fails if it has not started yet.
fn running_of(live: Live) -> Result<Option<Tested>, NotTested> {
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

async fn unpack(name: Name, archive: Body) -> Result<App, NotDeployed> {
    let unpacked = spawn_blocking(move || App::from_archive(name, archive.as_ref())).await;
    let app = unpacked.unwrap_or_else(|error| Err(error.to_string()));
    app.map_err(|problem| {
        let failure = Reason::InvalidApp.into();
        NotDeployed::DoesNotRun(NotServing { problem, failure })
    })
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeSet,
        pin::{Pin, pin},
        sync::{
            MutexGuard, PoisonError,
            atomic::{AtomicI64, Ordering},
        },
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
        feed::Refusal,
        github,
        kv_store::KvStore,
        manifest,
        policy::Capability,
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

    /// A catalogue in memory. Its changes change only policies and feeds, so that only [`Deployments`] keeps a late load from undoing them. It pauses no feed.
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
        policies: std::sync::Mutex<BTreeMap<Name, Policy>>,
        /// The last [`Policy::stamp`].
        written: AtomicI64,
        /// Takes the place of the policy that is read next, right after that.
        late: std::sync::Mutex<Option<Policy>>,
        feeds: std::sync::Mutex<BTreeMap<Name, KeptFeed>>,
        /// By the number of the version.
        releases: std::sync::Mutex<BTreeMap<(Name, u32), KeptRelease>>,
        /// Whether versions have a manifest. That of version 3 also requests keys and values.
        has_manifests: bool,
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

        fn policies(&self) -> MutexGuard<'_, BTreeMap<Name, Policy>> {
            self.policies.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn feeds(&self) -> MutexGuard<'_, BTreeMap<Name, KeptFeed>> {
            self.feeds.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn releases(&self) -> MutexGuard<'_, BTreeMap<(Name, u32), KeptRelease>> {
            self.releases.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn check_policy(&self, name: &Name, policy: &Policy) -> Result<(), NotStored> {
            let current = self.policies().get(name).and_then(Policy::stamp);
            if current == policy.stamp() {
                Ok(())
            } else {
                Err(NotStored::Failed("the policy has changed".into()))
            }
        }

        fn write_policy(&self, name: &Name, policy: &mut Policy) {
            policy.set_stamp(self.written.fetch_add(1, Ordering::Relaxed) + 1);
            self.policies().insert(name.clone(), policy.clone());
        }
    }

    impl Store for Kept {
        async fn check(&self) -> Result<(), AnyError> {
            Ok(())
        }

        async fn save(
            &self,
            app: &App,
            policy: &Policy,
            release: Option<(&Feed, &Source, &str)>,
        ) -> Result<Version, NotStored> {
            self.keep(&app.name, 2)?;
            self.put_policy(&app.name, &mut policy.clone()).await?;
            let key = (app.name.clone(), 2);
            self.releases().remove(&key);
            if let Some((feed, source, tag)) = release {
                assert_eq!(feed.wanted().0, source);
                assert_eq!(feed.summary()["live"], tag);
                let kept = KeptRelease {
                    source: source.clone(),
                    tag: tag.to_owned(),
                    sha256: feed.digest(tag).map(str::to_owned),
                };
                self.releases().insert(key, kept);
                self.put_feed(&app.name, feed, None).await?;
            }
            Ok(version(2))
        }

        async fn make_live(
            &self,
            app: &App,
            kept: Version,
            policy: &Policy,
        ) -> Result<(), NotStored> {
            self.check_policy(&app.name, policy)?;
            self.keep(&app.name, kept.number())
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
                _ if self.has_manifests => br#"
                    local mode = require("@neocloud/env").get("MODE")
                    if mode == "broken" then error(mode) end
                    require("@neocloud/http").on_request(function() return mode or "none" end)
                "#
                .to_vec(),
                number => script(&format!("kept {number}")),
            };
            let mut files = BTreeMap::from([(MAIN.to_owned(), script)]);
            if self.has_manifests {
                let manifest = if kept.number() == 3 {
                    r#"{ "apis": ["neocloud:env", "neocloud:http", "neocloud:kv"] }"#
                } else {
                    r#"{ "apis": ["neocloud:env", "neocloud:http"] }"#
                };
                files.insert(manifest::FILE.to_owned(), manifest.into());
            }
            match name.as_str() {
                "broken" => Err("the connection is lost".into()),
                "gone" => Ok(None),
                _ => Ok(Some(App::new(Name::new(&name)?, AppFiles::from(files))?)),
            }
        }

        async fn versions(&self, _: &Name) -> Result<Vec<KeptVersion>, AnyError> {
            Ok(vec![KeptVersion {
                version: version(3),
                deployed_at: String::new(),
                live_at: String::new(),
            }])
        }

        async fn version_release(
            &self,
            name: &Name,
            version: Version,
        ) -> Result<Option<KeptRelease>, AnyError> {
            let key = (name.clone(), version.number());
            Ok(self.releases().get(&key).cloned())
        }

        async fn policy(&self, name: &Name) -> Result<Option<Policy>, AnyError> {
            let policy = self.policies().get(name).cloned();
            let late = self.late.lock().unwrap().take();
            if let Some(mut late) = late {
                self.write_policy(name, &mut late);
            }
            Ok(policy)
        }

        async fn put_policy(&self, name: &Name, policy: &mut Policy) -> Result<(), NotStored> {
            self.check_policy(name, policy)?;
            self.write_policy(name, policy);
            Ok(())
        }

        async fn feed(&self, name: &Name) -> Result<Option<KeptFeed>, AnyError> {
            Ok(self.feeds().get(name).cloned())
        }

        async fn put_feed(
            &self,
            name: &Name,
            feed: &Feed,
            archive: Option<&[u8]>,
        ) -> Result<(), NotStored> {
            assert_eq!(feed.candidate().is_some(), archive.is_some());
            let kept = (feed.clone(), archive.map(<[u8]>::to_vec));
            self.feeds().insert(name.clone(), kept);
            Ok(())
        }

        async fn remove(&self, name: &Name) -> Result<bool, NotStored> {
            let had_feed = self.feeds().remove(name).is_some();
            self.policies().remove(name);
            self.releases().retain(|(app, _), _| app != name);
            Ok(had_feed)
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
        let key = SecretKey::parse(&"a".repeat(64), "token").unwrap();
        Arc::new(Deployments::new(apps, store, Some(key)))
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
        let deployed = try_to_deploy(deployments, name).await;
        assert!(deployed.is_ok_and(|deployed| deployed == version(2)));
    }

    /// An app without a manifest.
    async fn try_to_deploy(
        deployments: &Deployments<Kept>,
        name: &str,
    ) -> Result<Version, NotDeployed> {
        let archive = archive_of(&script("deployed"));
        deployments.deploy(Name::new(name).unwrap(), archive).await
    }

    fn archive_of(script: &[u8]) -> Body {
        let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        let mut header = tar::Header::new_gnu();
        header.set_size(script.len() as u64);
        archive.append_data(&mut header, MAIN, script).unwrap();
        let mut body = body();
        body.add(&archive.into_inner().unwrap().finish().unwrap())
            .unwrap();
        body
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
        // The deployment has loaded `shop` once, for what it had before there were policies.
        assert_eq!(loaded(&deployments), ["first", "shop", "last"]);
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

    #[tokio::test]
    async fn a_decision_with_an_outdated_policy_changes_nothing() {
        let deployments = restoring(&["shop"], "").await;
        answer_of(&deployments, "shop").await;
        let shop = Name::new("shop").unwrap();
        for attempt in ["deploy", "roll back", "change"] {
            let mut late = deployments.store.policies()[&shop].clone();
            late.set_plain("LATE", attempt).unwrap();
            let record = late.to_record();
            *deployments.store.late.lock().unwrap() = Some(late);
            let problem = match attempt {
                "deploy" => match try_to_deploy(&deployments, "shop").await {
                    Err(NotDeployed::NotStored(problem)) => Some(problem),
                    _ => None,
                },
                "roll back" => match roll_back(&deployments, 3).await {
                    Err(NotRolledBack::NotDeployed(NotDeployed::NotStored(problem))) => {
                        Some(problem)
                    }
                    _ => None,
                },
                _ => {
                    let change = br#"{ "settings": { "MODE": "fast" } }"#;
                    let change = AccessChange::parse(change).unwrap();
                    match deployments.change_access(&shop, &change).await {
                        Err(NotReviewed::NotStored(problem)) => Some(problem),
                        _ => None,
                    }
                }
            };
            assert!(matches!(problem, Some(NotStored::Failed(_))), "{attempt}");
            let kept = deployments.store.policies()[&shop].to_record();
            assert_eq!(kept, record, "{attempt}");
            assert_eq!(answer_of(&deployments, "shop").await, b"kept 1");
        }
        // The next one reads the current policy.
        deploy(&deployments, "shop").await;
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
        // Only for version 3: the live one for what it had before there were policies, and then that version.
        assert_eq!(loaded(&deployments), ["shop", "shop"]);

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

    /// Lets `change` ask for its turn while something else holds `changing`.
    fn assert_waits<F: Future>(change: Pin<&mut F>) {
        let first = change.poll(&mut Context::from_waker(Waker::noop()));
        assert!(first.is_pending(), "it does not wait for its turn");
    }

    async fn create(deployments: &Deployments<Kept>, answer: &str) -> Result<Version, NotCreated> {
        let name = Name::new("shop").unwrap();
        deployments.create(name, archive_of(&script(answer))).await
    }

    #[tokio::test]
    async fn only_the_first_of_two_creations_at_once_gets_the_name() {
        let deployments = with_store(Kept::default());
        let changing = deployments.changing.lock().await;
        // Both are sent while the name is free, and get their turns in this order.
        let mut first = pin!(create(&deployments, "first"));
        let mut second = pin!(create(&deployments, "second"));
        assert_waits(first.as_mut());
        assert_waits(second.as_mut());
        drop(changing);
        let (first, second) = tokio::join!(first, second);
        assert!(first.is_ok_and(|created| created == version(2)));
        assert!(matches!(second, Err(NotCreated::Taken)));
        assert_eq!(keeping(&deployments), [(2, None)]);
        assert_eq!(answer_of(&deployments, "shop").await, b"first");
        // The refusal is no problem of the app that has the name.
        assert!(problem_of(&deployments).is_none());
    }

    #[tokio::test]
    async fn a_creation_does_not_replace_an_app_that_is_still_starting() {
        let deployments = restoring(&["shop"], "shop").await;
        let created = during_a_load(&deployments, create(&deployments, "created")).await;
        assert!(matches!(created, Err(NotCreated::Taken)));
        assert_eq!(answer_of(&deployments, "shop").await, b"kept 1");
        assert_eq!(keeping(&deployments), []);
    }

    #[tokio::test]
    async fn a_name_is_taken_by_all_that_is_kept_for_it() {
        let shop = Name::new("shop").unwrap();
        for kept in ["source", "policy"] {
            let deployments = with_store(Kept::default());
            if kept == "source" {
                let source = Source::new("flying-dice/shop", "shop.tar.gz").unwrap();
                let feed = (Feed::new(source, false), None);
                deployments.store.feeds().insert(shop.clone(), feed);
            } else {
                // As after a deployment that the store has made without an answer.
                let policy = Policy::new(shop.clone());
                deployments.store.policies().insert(shop.clone(), policy);
            }
            let created = create(&deployments, "created").await;
            assert!(matches!(created, Err(NotCreated::Taken)), "{kept}");
            assert_eq!(keeping(&deployments), [], "{kept}");
            assert!(deployments.remove(&shop).await.is_ok());
            assert!(create(&deployments, "created").await.is_ok(), "{kept}");
        }
    }

    #[tokio::test]
    async fn a_creation_that_fails_leaves_the_name_free() {
        let deployments = with_store(Kept::default());
        let shop = Name::new("shop").unwrap();
        let broken = deployments.create(shop, archive_of(br#"error("no")"#));
        assert!(matches!(
            broken.await,
            Err(NotCreated::NotDeployed(NotDeployed::DoesNotRun(_)))
        ));
        let problem = problem_of(&deployments).unwrap();
        assert_eq!(problem["event"], "deployment_failed");
        assert!(create(&deployments, "created").await.is_ok());
        assert!(problem_of(&deployments).is_none());
    }

    fn revision_of(deployments: &Deployments<Kept>) -> Revision {
        let live = deployments.apps.get(&Name::new("shop").unwrap());
        live.expect("there is no such app").revision
    }

    async fn replace(
        deployments: &Deployments<Kept>,
        seen: Revision,
        answer: &str,
    ) -> Result<Version, NotReplaced> {
        let name = Name::new("shop").unwrap();
        let archive = archive_of(&script(answer));
        deployments.replace(name, seen, archive).await
    }

    #[tokio::test]
    async fn only_the_first_of_two_replacements_at_once_is_made() {
        let deployments = with_store(Kept::default());
        deploy(&deployments, "shop").await;
        let seen = revision_of(&deployments);
        let changing = deployments.changing.lock().await;
        let mut first = pin!(replace(&deployments, seen, "first"));
        let mut second = pin!(replace(&deployments, seen, "second"));
        assert_waits(first.as_mut());
        assert_waits(second.as_mut());
        drop(changing);
        let (first, second) = tokio::join!(first, second);
        assert!(first.is_ok());
        assert!(matches!(second, Err(NotReplaced::Changed)));
        assert_eq!(answer_of(&deployments, "shop").await, b"first");
        assert!(problem_of(&deployments).is_none());
        // Whoever has seen the first one can replace it.
        let seen = revision_of(&deployments);
        assert!(replace(&deployments, seen, "third").await.is_ok());
        assert_eq!(answer_of(&deployments, "shop").await, b"third");
    }

    #[tokio::test]
    async fn a_replacement_does_not_bring_back_an_app_removed_before_its_turn() {
        let deployments = with_store(Kept::default());
        deploy(&deployments, "shop").await;
        let seen = revision_of(&deployments);
        let before = keeping(&deployments);
        let changing = deployments.changing.lock().await;
        let mut removed = pin!(remove(&deployments, "shop"));
        let mut replaced = pin!(replace(&deployments, seen, "replaced"));
        assert_waits(removed.as_mut());
        assert_waits(replaced.as_mut());
        drop(changing);
        let ((), replaced) = tokio::join!(removed, replaced);
        assert!(matches!(replaced, Err(NotReplaced::Changed)));
        assert_eq!(live_version(&deployments), None);
        assert_eq!(keeping(&deployments), before);
        assert!(deployments.store.policies().is_empty());
        // Nor does it leave logs of an app that is not there.
        let shop = Name::new("shop").unwrap();
        assert!(deployments.apps.logs.read(&shop, 1).is_none());
    }

    #[tokio::test]
    async fn a_replacement_does_not_take_an_app_created_again_before_its_turn() {
        let deployments = with_store(Kept::default());
        deploy(&deployments, "shop").await;
        let seen = revision_of(&deployments);
        let changing = deployments.changing.lock().await;
        let mut removed = pin!(remove(&deployments, "shop"));
        let mut created = pin!(create(&deployments, "created"));
        let mut replaced = pin!(replace(&deployments, seen, "replaced"));
        assert_waits(removed.as_mut());
        assert_waits(created.as_mut());
        assert_waits(replaced.as_mut());
        drop(changing);
        let ((), created, replaced) = tokio::join!(removed, created, replaced);
        // With the same version as the one that was seen.
        assert!(created.is_ok_and(|created| created == version(2)));
        assert!(matches!(replaced, Err(NotReplaced::Changed)));
        assert_eq!(answer_of(&deployments, "shop").await, b"created");
    }

    #[tokio::test]
    async fn a_replacement_does_not_take_an_app_that_has_started_since() {
        let deployments = restoring(&["shop"], "shop").await;
        let seen = revision_of(&deployments);
        let replaced = during_a_load(&deployments, replace(&deployments, seen, "replaced")).await;
        assert!(matches!(replaced, Err(NotReplaced::Changed)));
        assert_eq!(answer_of(&deployments, "shop").await, b"kept 1");
    }

    #[tokio::test]
    async fn a_rollback_and_an_access_change_make_another_revision() {
        let deployments = restoring(&["shop"], "").await;
        answer_of(&deployments, "shop").await;
        for attempt in ["roll back", "change"] {
            let seen = revision_of(&deployments);
            if attempt == "roll back" {
                // To the version that is live.
                assert!(roll_back(&deployments, 1).await.is_ok());
            } else {
                change(&deployments, "shop", r#"{ "grant": ["@neocloud/kv"] }"#).await;
            }
            assert_eq!(live_version(&deployments), Some(1));
            let replaced = replace(&deployments, seen, "replaced").await;
            assert!(matches!(replaced, Err(NotReplaced::Changed)), "{attempt}");
            assert_eq!(answer_of(&deployments, "shop").await, b"kept 1");
        }
    }

    #[tokio::test]
    async fn a_replacement_that_fails_leaves_the_app_and_its_revision() {
        let deployments = with_store(Kept::default());
        deploy(&deployments, "shop").await;
        let seen = revision_of(&deployments);
        let shop = Name::new("shop").unwrap();
        let broken = deployments.replace(shop, seen, archive_of(br#"error("no")"#));
        assert!(matches!(
            broken.await,
            Err(NotReplaced::NotDeployed(NotDeployed::DoesNotRun(_)))
        ));
        let problem = problem_of(&deployments).unwrap();
        assert_eq!(problem["event"], "deployment_failed");
        assert_eq!(answer_of(&deployments, "shop").await, b"deployed");
        assert_eq!(revision_of(&deployments), seen);
        assert!(replace(&deployments, seen, "replaced").await.is_ok());
    }

    #[tokio::test]
    async fn a_replacement_gets_no_more_than_was_granted() {
        let deployments = with_manifests(BTreeMap::new()).await;
        let seen = revision_of(&deployments);
        // Without a manifest, it asks for more.
        let refused = replace(&deployments, seen, "replaced").await;
        assert!(matches!(
            refused,
            Err(NotReplaced::NotDeployed(NotDeployed::NotAllowed(
                PolicyError::NotGranted(_)
            )))
        ));
        assert_eq!(keeping(&deployments), []);
        assert_eq!(answer_of(&deployments, "shop").await, b"none");
    }

    #[tokio::test]
    async fn a_replacement_is_no_first_deployment_if_the_store_has_removed_the_app() {
        // As after a removal that the store has made without an answer: only the server still has the app.
        let deployments = with_store(Kept::default());
        let gone = Name::new("gone").unwrap();
        let apps = &deployments.apps;
        apps.set(gone.clone(), Version::FIRST, State::Failed);
        let seen = apps.get(&gone).unwrap().revision;
        let archive = archive_of(&script("replaced"));
        let replaced = deployments.replace(gone.clone(), seen, archive).await;
        assert!(matches!(replaced, Err(NotReplaced::Changed)));
        assert_eq!(keeping(&deployments), []);
        assert!(deployments.store.policies().is_empty());
        assert!(apps.logs.problem(&gone).is_none());
    }

    #[tokio::test]
    async fn clients_replace_what_they_have_seen_and_others_see_no_revision() {
        const WANTS: &str = "X-NeoCloud-Revisions";
        const REVISION: &str = "X-NeoCloud-Revision";

        let deployments = with_store(Kept::default());
        let router = api::router(deployments.clone(), "token".to_owned());
        let service = TowerToHyperService::new(router);
        let send = async |sent: &str, headers: &[(&str, &str)], body: Vec<u8>| {
            let (method, path) = sent.split_once(' ').unwrap();
            let mut request = Request::builder()
                .method(method)
                .uri(path)
                .header("authorization", "Bearer token");
            for (name, value) in headers {
                request = request.header(*name, *value);
            }
            let request = request.body(axum::body::Body::from(body)).unwrap();
            let answer = service.call(request).await.unwrap();
            let status = answer.status().as_u16();
            let answer = to_bytes(answer.into_body(), 1 << 10).await.unwrap();
            (status, serde_json::from_slice::<Value>(&answer).unwrap())
        };
        let list = "GET /api/apps";
        let replace = "POST /api/apps/shop/replace";
        let archive = || archive_of(&script("replaced")).content;
        deploy(&deployments, "shop").await;

        let running =
            json!({ "name": "shop", "path": "/apps/shop/", "state": "running", "version": 2 });
        let plain = json!({ "apps": [running.clone()] });
        assert_eq!(send(list, &[], Vec::new()).await, (200, plain.clone()));
        let other = send(list, &[(WANTS, "2")], Vec::new()).await;
        assert_eq!(other, (200, plain));
        let seen = revision_of(&deployments).to_string();
        let mut with_revision = running.clone();
        with_revision["revision"] = json!(seen);
        let listed = send(list, &[(WANTS, "1")], Vec::new()).await;
        assert_eq!(listed, (200, json!({ "apps": [with_revision] })));

        let seen = seen.as_str();
        let quoted = format!("\"{seen}\"");
        let upper = "A".repeat(32);
        let wrong: [&[(&str, &str)]; 6] = [
            &[],
            &[(REVISION, "")],
            &[(REVISION, "2")],
            &[(REVISION, quoted.as_str())],
            &[(REVISION, upper.as_str())],
            &[(REVISION, seen), (REVISION, seen)],
        ];
        for headers in wrong {
            let (status, _) = send(replace, headers, archive()).await;
            assert_eq!(status, 400, "{headers:?}");
        }
        assert_eq!(answer_of(&deployments, "shop").await, b"deployed");

        let replaced = send(replace, &[(REVISION, seen)], archive()).await;
        assert_eq!(replaced, (201, running));
        assert_eq!(answer_of(&deployments, "shop").await, b"replaced");
        // The one has changed, and the other was never there.
        for sent in [replace, "POST /api/apps/blog/replace"] {
            let (status, refusal) = send(sent, &[(REVISION, seen)], archive()).await;
            assert_eq!(status, 409, "{sent}");
            assert!(refusal["error"].is_string());
        }
        let blog = Name::new("blog").unwrap();
        assert!(deployments.apps.get(&blog).is_none());
    }

    #[tokio::test]
    async fn a_version_that_goes_live_before_its_isolated_test_is_refused() {
        let deployments = restoring(&["shop"], "").await;
        answer_of(&deployments, "shop").await;
        let shop = Name::new("shop").unwrap();
        let changing = deployments.changing.lock().await;
        let mut rolled_back = pin!(roll_back(&deployments, 3));
        let mut tested = pin!(deployments.to_test_apart(&shop, version(3)));
        assert_waits(rolled_back.as_mut());
        // Version 3 is not live yet, so this gets past the first check.
        assert_waits(tested.as_mut());
        drop(changing);
        let (rolled_back, tested) = tokio::join!(rolled_back, tested);
        assert!(rolled_back.is_ok());
        assert!(matches!(tested, Err(NotTested::Live)));

        // The refusal keeps no place, and the version before can be tested now.
        let tested = deployments.to_test_apart(&shop, Version::FIRST).await;
        assert!(tested.is_ok_and(|tested| !tested.is_live));
        // A test that may go to the live version still does.
        let live = services(&deployments).await;
        let tested = to_test(&deployments, 3).await.ok().unwrap();
        assert!(tested.is_live && Arc::ptr_eq(&tested.app.services, &live));
    }

    #[tokio::test]
    async fn an_isolated_test_never_takes_the_live_version() {
        let deployments = with_store(Kept::default());
        let shop = Name::new("shop").unwrap();
        let test = |number| deployments.to_test_apart(&shop, version(number));
        assert!(matches!(
            test(1).await,
            Err(NotTested::NotThere(NotThere::NoApp))
        ));
        for state in [State::Starting, State::Failed] {
            deployments.apps.set(shop.clone(), Version::FIRST, state);
            assert!(matches!(test(1).await, Err(NotTested::Live)));
        }
        let tested = test(3).await.ok().unwrap();
        assert!(!tested.is_live);
        assert_eq!(answer_from(&tested.app).await, b"kept 3");
        assert!(matches!(test(4).await, Err(NotTested::Busy)));
        // Waiting for the place would not help.
        assert!(matches!(test(1).await, Err(NotTested::Live)));
        drop(tested);
        assert!(matches!(
            test(MISSING).await,
            Err(NotTested::NotThere(NotThere::NoVersion))
        ));
    }

    #[tokio::test]
    async fn conditional_requests_answer_409_and_the_others_stay_as_they_are() {
        let deployments = with_store(Kept::default());
        let router = api::router(deployments.clone(), "token".to_owned());
        let service = TowerToHyperService::new(router);
        let send = async |operation: &str, body: Vec<u8>| {
            let request = Request::post(format!("/api/apps/shop/{operation}"))
                .header("authorization", "Bearer token")
                .body(axum::body::Body::from(body))
                .unwrap();
            let answer = service.call(request).await.unwrap();
            let status = answer.status().as_u16();
            let answer = to_bytes(answer.into_body(), 1 << 10).await.unwrap();
            (status, serde_json::from_slice::<Value>(&answer).unwrap())
        };
        let archive = || archive_of(&script("deployed")).content;
        let running =
            json!({ "name": "shop", "path": "/apps/shop/", "state": "running", "version": 2 });
        assert_eq!(send("create", archive()).await, (201, running.clone()));
        let (status, refusal) = send("create", archive()).await;
        assert_eq!(status, 409);
        assert!(refusal["error"].as_str().unwrap().contains("`shop`"));
        assert_eq!(send("deployments", archive()).await, (201, running));

        let (status, _) = send("invoke-isolated", b"{}".to_vec()).await;
        assert_eq!(status, 400);
        let live = br#"{"version":2}"#.to_vec();
        let (status, _) = send("invoke-isolated", live.clone()).await;
        assert_eq!(status, 409);
        let (status, answer) = send("invoke", live).await;
        assert_eq!((status, &answer["live"]), (200, &json!(true)));
        let (status, answer) = send("invoke-isolated", br#"{"version":3}"#.to_vec()).await;
        assert_eq!((status, &answer["live"]), (200, &json!(false)));
        assert_eq!(answer["version"], 3);
        assert_eq!(answer["body"], "kept 3");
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
    async fn a_rollback_to_a_replaced_tag_is_no_problem_of_the_database() {
        for (failure, reason) in [
            (
                (|_| NotStored::Failed(Refusal::TagReplaced.into())) as fn(AnyError) -> NotStored,
                "tag_replaced",
            ),
            (NotStored::Failed, "database_failed"),
        ] {
            let deployments = with_store(Kept {
                names: Some(&["shop"]),
                failure: Some(failure),
                ..Kept::default()
            });
            assert!(deployments.restore().await.is_ok());
            answer_of(&deployments, "shop").await;
            assert!(roll_back(&deployments, 3).await.is_err());
            let problem = problem_of(&deployments).unwrap();
            assert_eq!(problem["event"], "rollback_failed");
            assert_eq!(problem["reason"], reason);
        }
    }

    /// `shop` and `notes`, with manifests, as after a start of the server with these policies.
    async fn with_manifests(policies: BTreeMap<Name, Policy>) -> Arc<Deployments<Kept>> {
        let deployments = with_store(Kept {
            names: Some(&["notes", "shop"]),
            policies: policies.into(),
            has_manifests: true,
            ..Kept::default()
        });
        assert!(deployments.restore().await.is_ok());
        state_of(&deployments, "shop").await;
        deployments
    }

    async fn change(deployments: &Deployments<Kept>, name: &str, change: &str) -> Review {
        let change = AccessChange::parse(change.as_bytes()).unwrap();
        let name = Name::new(name).unwrap();
        let review = deployments.change_access(&name, &change).await;
        review.ok().expect("the change is refused")
    }

    #[tokio::test]
    async fn a_later_version_gets_no_more_until_an_operator_grants_it() {
        let deployments = with_manifests(BTreeMap::new()).await;
        let refused = roll_back(&deployments, 3).await;
        assert!(matches!(
            refused,
            Err(NotRolledBack::NotDeployed(NotDeployed::NotAllowed(
                PolicyError::NotGranted(_)
            )))
        ));
        let problem = problem_of(&deployments).unwrap();
        assert_eq!(problem["event"], "rollback_failed");
        assert_eq!(problem["reason"], "not_allowed");
        // To leave out the manifest asks for more, too.
        let refused = try_to_deploy(&deployments, "shop").await;
        assert!(matches!(
            refused,
            Err(NotDeployed::NotAllowed(PolicyError::NotGranted(_)))
        ));
        assert_eq!(keeping(&deployments), []);
        assert_eq!(live_version(&deployments), Some(1));
        assert_eq!(answer_of(&deployments, "shop").await, b"none");

        // Before the version that needs it is there.
        let review = change(&deployments, "shop", r#"{ "grant": ["@neocloud/kv"] }"#).await;
        assert!(review.problem.is_none() && review.report.unused.len() == 1);
        assert!(roll_back(&deployments, 3).await.is_ok());
        assert_eq!(live_version(&deployments), Some(3));
    }

    #[tokio::test]
    async fn apps_keep_their_own_settings_after_a_restart_and_a_rollback() {
        let deployments = with_manifests(BTreeMap::new()).await;
        for name in ["shop", "notes"] {
            let secret = format!(r#"{{ "secrets": {{ "MODE": "of {name}" }} }}"#);
            let review = change(&deployments, name, &secret).await;
            assert!(review.problem.is_none() && !review.report.is_pending);
        }
        let policies = deployments.store.policies().clone();
        let restarted = with_manifests(policies).await;
        for deployments in [&deployments, &restarted] {
            assert!(roll_back(deployments, 4).await.is_ok());
            assert_eq!(answer_of(deployments, "shop").await, b"of shop");
            assert_eq!(answer_of(deployments, "notes").await, b"of notes");
        }
        let removal = r#"{ "secrets": { "MODE": null } }"#;
        change(&restarted, "shop", removal).await;
        assert_eq!(answer_of(&restarted, "shop").await, b"none");
        assert_eq!(answer_of(&restarted, "notes").await, b"of notes");
    }

    #[tokio::test]
    async fn an_app_stops_if_it_cannot_run_with_a_change() {
        let deployments = with_manifests(BTreeMap::new()).await;
        let earlier = services(&deployments).await;
        let review = change(&deployments, "shop", r#"{ "withdraw": ["@neocloud/env"] }"#).await;
        assert!(matches!(
            review.problem,
            Some(NotDeployed::NotAllowed(PolicyError::NotGranted(_)))
        ));
        assert!(matches!(review.state, State::Failed) && earlier.is_replaced());
        assert_eq!(problem_of(&deployments).unwrap()["reason"], "not_allowed");

        let granted = r#"{ "grant": ["@neocloud/env"], "settings": { "MODE": "broken" } }"#;
        let review = change(&deployments, "shop", granted).await;
        let Some(NotDeployed::DoesNotRun(not_serving)) = review.problem else {
            panic!("it runs");
        };
        assert!(!not_serving.problem.contains("broken"), "{not_serving}");
        assert_eq!(problem_of(&deployments).unwrap()["event"], "start_failed");

        change(
            &deployments,
            "shop",
            r#"{ "settings": { "MODE": "fast" } }"#,
        )
        .await;
        assert_eq!(answer_of(&deployments, "shop").await, b"fast");
        assert!(problem_of(&deployments).is_none());
        // What is there already starts nothing again.
        let running = services(&deployments).await;
        change(
            &deployments,
            "shop",
            r#"{ "settings": { "MODE": "fast" } }"#,
        )
        .await;
        assert!(!running.is_replaced());
    }

    #[tokio::test]
    async fn a_test_needs_the_grants_and_gets_no_value_of_an_operator() {
        let not_allowed = |tested: Result<Tested, NotTested>| {
            matches!(
                tested,
                Err(NotTested::NotAllowed(PolicyError::NotGranted(_)))
            )
        };
        let deployments = with_manifests(BTreeMap::new()).await;
        assert!(not_allowed(to_test(&deployments, 3).await));

        let secret = r#"{ "secrets": { "MODE": "pears" } }"#;
        change(&deployments, "shop", secret).await;
        let earlier = to_test(&deployments, 4).await.ok().unwrap();
        assert!(!earlier.app.app.hides_messages());
        assert_eq!(answer_from(&earlier.app).await, b"none");
        // `invoke` shows nothing of what this one answers.
        let live = to_test(&deployments, 1).await.ok().unwrap();
        assert!(live.is_live && live.app.app.hides_messages());
        drop((earlier, live));

        // Neither the live version nor another one runs in a test once it may not.
        change(&deployments, "shop", r#"{ "withdraw": ["@neocloud/env"] }"#).await;
        for number in [1, 4] {
            assert!(not_allowed(to_test(&deployments, number).await));
        }
    }

    /// Of an app without a manifest. Gives what the operator sees then.
    async fn push(deployments: &Deployments<Kept>, tag: &str, script: &[u8]) -> Value {
        let source = Source::new("flying-dice/shop", "shop.tar.gz").unwrap();
        let shop = Name::new("shop").unwrap();
        let archive = archive_of(script);
        let pushed = deployments.push(&shop, source, tag.to_owned(), archive);
        pushed.await.ok().expect("the release is refused")
    }

    /// The candidate that `seen` has.
    async fn promote(
        deployments: &Deployments<Kept>,
        seen: &Value,
        grant: &[Capability],
    ) -> Result<Value, NotReleased> {
        let text = |name: &str| seen["candidate"][name].as_str().unwrap().to_owned();
        let of_source = |name: &str| seen[name].as_str().unwrap();
        let promotion = Promotion {
            source: Source::new(of_source("repository"), of_source("asset")).unwrap(),
            tag: text("tag"),
            sha256: text("sha256"),
            grant: BTreeSet::from_iter(grant.iter().copied()),
        };
        let shop = Name::new("shop").unwrap();
        deployments.promote(&shop, promotion).await
    }

    /// Lets `shop` follow a repository, with automatic updates.
    async fn follow(deployments: &Deployments<Kept>, repository: &str) {
        let change = SourceChange {
            source: Source::new(repository, "shop.tar.gz").unwrap(),
            automatic: true,
            pinned: None,
            resume: false,
        };
        let shop = Name::new("shop").unwrap();
        assert!(deployments.set_source(&shop, change).await.is_ok());
    }

    /// An app that is new, with automatic updates.
    async fn following() -> Arc<Deployments<Kept>> {
        let deployments = with_store(Kept::default());
        follow(&deployments, "flying-dice/shop").await;
        deployments
    }

    #[tokio::test]
    async fn a_promotion_is_only_for_the_source_that_was_seen() {
        let deployments = following().await;
        let shop = Name::new("shop").unwrap();
        let seen = push(&deployments, "v1", &script("one")).await;
        follow(&deployments, "flying-dice/mirror").await;
        let mirror = Source::new("flying-dice/mirror", "shop.tar.gz").unwrap();
        let archive = archive_of(&script("one"));
        let pushed = deployments.push(&shop, mirror, "v1".to_owned(), archive);
        let now = pushed.await.ok().expect("the release is refused");
        // Only the source tells them apart.
        assert_eq!(now["candidate"]["sha256"], seen["candidate"]["sha256"]);

        let refused = promote(&deployments, &seen, &[Capability::Legacy]).await;
        assert!(matches!(
            refused,
            Err(NotReleased::Refused(Refusal::OtherSource))
        ));
        assert_eq!(live_version(&deployments), None);
        let source = deployments.source(&shop).await.ok().unwrap();
        assert_eq!(source, now);

        let promoted = promote(&deployments, &now, &[Capability::Legacy]).await;
        assert_eq!(promoted.ok().unwrap()["live"], "v1");
    }

    #[tokio::test]
    async fn a_rollback_to_a_replaced_tag_starts_nothing() {
        let deployments = following().await;
        let shop = Name::new("shop").unwrap();
        let seen = push(&deployments, "v1", &script("one")).await;
        let promoted = promote(&deployments, &seen, &[Capability::Legacy]).await;
        assert!(promoted.is_ok());
        let replaced = KeptRelease {
            source: Source::new("flying-dice/shop", "shop.tar.gz").unwrap(),
            tag: "v1".to_owned(),
            sha256: Some(github::hash(b"other")),
        };
        let key = (shop.clone(), BROKEN);
        deployments
            .store
            .releases()
            .insert(key.clone(), replaced.clone());
        // So that a policy that is read or made before the check shows.
        let policies = std::mem::take(&mut *deployments.store.policies());
        let feeds = deployments.store.feeds().clone();
        let before = loaded(&deployments);

        // This version fails once it starts, which would be another problem.
        let refused = roll_back(&deployments, BROKEN).await;
        let Err(NotRolledBack::NotDeployed(NotDeployed::NotStored(NotStored::Failed(problem)))) =
            refused
        else {
            panic!("the tag has two contents");
        };
        let refusal = problem.downcast_ref::<Refusal>();
        assert_eq!(refusal, Some(&Refusal::TagReplaced), "{problem}");
        let problem = problem_of(&deployments).unwrap();
        assert_eq!(problem["event"], "rollback_failed");
        assert_eq!(problem["reason"], "tag_replaced");
        assert!(deployments.store.policies().is_empty());
        assert_eq!(*deployments.store.feeds(), feeds);
        assert_eq!(loaded(&deployments), before);
        assert_eq!(keeping(&deployments).len(), 1);
        assert_eq!(answer_of(&deployments, "shop").await, b"one");

        // Neither a release of another source nor one without a digest is in conflict.
        *deployments.store.policies() = policies;
        let other = KeptRelease {
            source: Source::new("flying-dice/mirror", "shop.tar.gz").unwrap(),
            ..replaced.clone()
        };
        let old = KeptRelease {
            sha256: None,
            ..replaced
        };
        for release in [other, old] {
            deployments.store.releases().insert(key.clone(), release);
            let started = roll_back(&deployments, BROKEN).await;
            assert!(matches!(
                started,
                Err(NotRolledBack::NotDeployed(NotDeployed::DoesNotRun(_)))
            ));
        }
    }

    #[tokio::test]
    async fn a_source_that_comes_back_has_its_live_release_but_no_approval() {
        let deployments = following().await;
        let shop = Name::new("shop").unwrap();
        let live = async || deployments.source(&shop).await.ok().unwrap()["live"].clone();
        let seen = push(&deployments, "v1", &script("one")).await;
        let promoted = promote(&deployments, &seen, &[Capability::Legacy]).await;
        assert!(promoted.is_ok());
        follow(&deployments, "flying-dice/mirror").await;
        assert_eq!(live().await, Value::Null);
        follow(&deployments, "flying-dice/shop").await;
        assert_eq!(live().await, "v1");

        let seen = push(&deployments, "v1", &script("one")).await;
        assert_eq!(seen["candidate"], Value::Null);
        let seen = push(&deployments, "v2", &script("two")).await;
        assert_eq!(seen["live"], "v1");
        assert_eq!(seen["candidate"]["held_for"], json!(["new_source"]));
        assert_eq!(keeping(&deployments).len(), 1);
        assert_eq!(answer_of(&deployments, "shop").await, b"one");

        // Nothing says which content a version from before digests had.
        for release in deployments.store.releases().values_mut() {
            release.sha256 = None;
        }
        follow(&deployments, "flying-dice/mirror").await;
        follow(&deployments, "flying-dice/shop").await;
        assert_eq!(live().await, Value::Null);
    }

    #[tokio::test]
    async fn the_first_source_of_a_live_app_starts_with_the_grants_of_its_version() {
        let deployments = with_store(Kept::default());
        deploy(&deployments, "shop").await;
        follow(&deployments, "flying-dice/shop").await;
        let seen = push(&deployments, "v1", &script("one")).await;
        assert_eq!(seen["candidate"]["held_for"], json!(["new_source"]));
        assert_eq!(seen["candidate"]["new_grants"], json!([]));

        // The policy still counts.
        change(&deployments, "shop", r#"{ "withdraw": ["legacy"] }"#).await;
        let shop = Name::new("shop").unwrap();
        let seen = deployments.source(&shop).await.ok().unwrap();
        let holds = json!(["new_source", "more_grants"]);
        assert_eq!(seen["candidate"]["held_for"], holds);
        assert_eq!(seen["candidate"]["new_grants"], json!(["legacy"]));
    }

    #[tokio::test]
    async fn an_app_that_only_has_a_source_can_be_removed() {
        let deployments = following().await;
        let shop = Name::new("shop").unwrap();
        let seen = push(&deployments, "v1", br#"error("no")"#).await;
        let promoted = promote(&deployments, &seen, &[Capability::Legacy]).await;
        assert!(promoted.is_err());
        assert_eq!(live_version(&deployments), None);
        assert!(deployments.apps.logs.read(&shop, 1).is_some());

        remove(&deployments, "shop").await;
        assert!(deployments.store.feeds().is_empty());
        assert!(deployments.apps.logs.read(&shop, 1).is_none());
        let again = deployments.remove(&shop).await;
        assert!(matches!(again, Ok(false)));
    }

    #[tokio::test]
    async fn a_release_takes_over_once_and_a_broken_one_never() {
        let deployments = following().await;
        let seen = push(&deployments, "v1", &script("one")).await;
        let holds = json!(["new_source", "more_grants"]);
        assert_eq!(seen["candidate"]["held_for"], holds);
        assert_eq!(live_version(&deployments), None);
        let refused = promote(&deployments, &seen, &[]).await;
        assert!(matches!(
            refused,
            Err(NotReleased::NotDeployed(NotDeployed::NotAllowed(_)))
        ));
        assert_eq!(live_version(&deployments), None);
        assert!(deployments.store.policies().is_empty());
        let promoted = promote(&deployments, &seen, &[Capability::Legacy]).await;
        assert_eq!(promoted.ok().unwrap()["live"], "v1");

        let seen = push(&deployments, "v2", br#"error("no")"#).await;
        assert_eq!(seen["problem"], "did_not_start");
        assert_eq!(seen["candidate"]["held_for"], json!(["tried_before"]));
        assert_eq!(answer_of(&deployments, "shop").await, b"one");
        let problem = problem_of(&deployments).unwrap();
        assert_eq!(problem["event"], "deployment_failed");

        for _ in 0..2 {
            let seen = push(&deployments, "v3", &script("three")).await;
            assert_eq!(seen["live"], "v3");
        }
        // One that comes late.
        let seen = push(&deployments, "v1", &script("one")).await;
        assert_eq!(seen["live"], "v3");
        assert_eq!(answer_of(&deployments, "shop").await, b"three");
        assert_eq!(keeping(&deployments), [(2, None), (2, Some(2))]);
    }

    #[tokio::test]
    async fn an_update_does_not_bring_back_what_was_withdrawn() {
        let deployments = following().await;
        let seen = push(&deployments, "v1", &script("one")).await;
        let promoted = promote(&deployments, &seen, &[Capability::Legacy]).await;
        assert!(promoted.is_ok());
        change(&deployments, "shop", r#"{ "withdraw": ["legacy"] }"#).await;
        let seen = push(&deployments, "v2", &script("two")).await;
        assert_eq!(seen["live"], "v1");
        assert_eq!(seen["candidate"]["held_for"], json!(["more_grants"]));
        assert_eq!(seen["candidate"]["new_grants"], json!(["legacy"]));
        assert_eq!(keeping(&deployments).len(), 1);
        let promoted = promote(&deployments, &seen, &[Capability::Legacy]).await;
        assert_eq!(promoted.ok().unwrap()["live"], "v2");
        assert_eq!(answer_of(&deployments, "shop").await, b"two");
    }

    #[tokio::test]
    async fn a_release_with_an_outdated_policy_stays_a_candidate() {
        let deployments = following().await;
        let shop = Name::new("shop").unwrap();
        let seen = push(&deployments, "v1", &script("one")).await;
        let promoted = promote(&deployments, &seen, &[Capability::Legacy]).await;
        assert!(promoted.is_ok());
        for attempt in ["push", "promote"] {
            // Before the late change, because this reads the policy too.
            let seen = deployments.source(&shop).await.ok().unwrap();
            let mut late = deployments.store.policies()[&shop].clone();
            late.set_plain("LATE", attempt).unwrap();
            let record = late.to_record();
            *deployments.store.late.lock().unwrap() = Some(late);
            let result = if attempt == "push" {
                let source = Source::new("flying-dice/shop", "shop.tar.gz").unwrap();
                let archive = archive_of(&script("two"));
                let pushed = deployments.push(&shop, source, "v2".to_owned(), archive);
                pushed.await
            } else {
                promote(&deployments, &seen, &[Capability::Legacy]).await
            };
            let Err(NotReleased::NotDeployed(NotDeployed::NotStored(problem))) = result else {
                panic!("{attempt}: the store takes it");
            };
            assert!(matches!(problem, NotStored::Failed(_)), "{attempt}");
            let kept = deployments.store.policies()[&shop].to_record();
            assert_eq!(kept, record, "{attempt}");
            let seen = deployments.source(&shop).await.ok().unwrap();
            assert_eq!(seen["live"], "v1", "{attempt}");
            assert_eq!(seen["candidate"]["tag"], "v2", "{attempt}");
            assert_eq!(answer_of(&deployments, "shop").await, b"one");
        }
        // The next one reads the current policy.
        let seen = deployments.source(&shop).await.ok().unwrap();
        let promoted = promote(&deployments, &seen, &[Capability::Legacy]).await;
        assert_eq!(promoted.ok().unwrap()["live"], "v2");
        assert_eq!(answer_of(&deployments, "shop").await, b"two");
    }

    #[tokio::test]
    async fn a_candidate_stays_visible_if_the_store_does_not_take_its_version() {
        for (failure, is_visible) in [
            (NotStored::Failed as fn(AnyError) -> NotStored, true),
            // The store can have the newer feed then.
            (NotStored::Unsure, false),
        ] {
            let first = following().await;
            let seen = push(&first, "v1", &script("one")).await;
            let promoted = promote(&first, &seen, &[Capability::Legacy]).await;
            assert!(promoted.is_ok());
            let deployments = with_store(Kept {
                failure: Some(failure),
                policies: first.store.policies().clone().into(),
                feeds: first.store.feeds().clone().into(),
                ..Kept::default()
            });
            let shop = Name::new("shop").unwrap();
            let source = Source::new("flying-dice/shop", "shop.tar.gz").unwrap();
            let archive = archive_of(&script("two"));
            let pushed = deployments.push(&shop, source, "v2".to_owned(), archive);
            assert!(pushed.await.is_err());
            let seen = deployments.source(&shop).await.ok().unwrap();
            assert_eq!(seen["live"], "v1");
            assert_eq!(seen["candidate"].is_object(), is_visible);
            assert_eq!(live_version(&deployments), None);
        }
    }

    /// With `shop` live, and a release of its new source that waits. Also gives what the operator sees of that.
    async fn with_candidate() -> (Arc<Deployments<Kept>>, Value) {
        let deployments = with_store(Kept::default());
        deploy(&deployments, "shop").await;
        follow(&deployments, "flying-dice/shop").await;
        let seen = push(&deployments, "v1", &script("one")).await;
        assert_eq!(seen["candidate"]["tag"], "v1");
        (deployments, seen)
    }

    fn promotion_of(seen: &Value) -> Value {
        json!({
            "repository": seen["repository"], "asset": seen["asset"],
            "tag": seen["candidate"]["tag"], "sha256": seen["candidate"]["sha256"],
            "grant": ["legacy"],
        })
    }

    /// Gives the status and the body, which is `null` if it is empty. `sent` is such as `GET /api/apps`.
    async fn send(
        deployments: &Arc<Deployments<Kept>>,
        sent: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (u16, Value) {
        let router = api::router(deployments.clone(), "token".to_owned());
        let service = TowerToHyperService::new(router);
        let (method, path) = sent.split_once(' ').unwrap();
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", "Bearer token");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let body = axum::body::Body::from(body.to_owned());
        let answer = service.call(request.body(body).unwrap()).await.unwrap();
        let status = answer.status().as_u16();
        let answer = to_bytes(answer.into_body(), 1 << 14).await.unwrap();
        (status, serde_json::from_slice(&answer).unwrap_or_default())
    }

    const SEEN: &str = "X-NeoCloud-Revision";
    const WANTS: &str = "X-NeoCloud-Revisions";
    const SOURCE: &str = r#"{"repository":"flying-dice/other","asset":"shop.tar.gz"}"#;
    const SETTING: &str = r#"{"settings":{"MODE":"fast"}}"#;

    fn guarded(promotion: &str) -> [(&'static str, String); 7] {
        [
            ("DELETE /api/apps/shop/guarded", String::new()),
            ("POST /api/apps/shop/guarded/access", SETTING.to_owned()),
            ("POST /api/apps/shop/guarded/source", SOURCE.to_owned()),
            ("POST /api/apps/shop/guarded/sync", String::new()),
            ("POST /api/apps/shop/guarded/promote", promotion.to_owned()),
            (
                "POST /api/apps/shop/guarded/rollback",
                r#"{"version":3}"#.to_owned(),
            ),
            ("POST /api/apps/shop/guarded/invoke", "{}".to_owned()),
        ]
    }

    #[tokio::test]
    async fn guarded_requests_need_the_revision_and_do_nothing_with_an_old_one() {
        let (deployments, candidate) = with_candidate().await;
        let promotion = promotion_of(&candidate).to_string();
        let old = revision_of(&deployments).to_string();
        let old = old.as_str();
        // A client that names no revision changes what the other one has seen.
        change(&deployments, "shop", r#"{"settings":{"A":"pears"}}"#).await;
        let now = revision_of(&deployments);
        let feeds = deployments.store.feeds().clone();
        let policy = || {
            let policies = deployments.store.policies();
            policies[&Name::new("shop").unwrap()].to_record()
        };
        let before = policy();
        let kept = keeping(&deployments);
        for is_removed in [false, true] {
            if is_removed {
                remove(&deployments, "shop").await;
            }
            for (sent, body) in guarded(&promotion) {
                let wrong: [&[(&str, &str)]; 3] =
                    [&[], &[(SEEN, "2")], &[(SEEN, old), (SEEN, old)]];
                for headers in wrong {
                    let (status, refusal) = send(&deployments, sent, headers, &body).await;
                    assert_eq!(status, 400, "{sent} {headers:?}");
                    assert!(refusal["error"].is_string());
                }
                let (status, refusal) = send(&deployments, sent, &[(SEEN, old)], &body).await;
                assert_eq!(status, 409, "{sent}");
                assert_eq!(refusal["code"], "stale_revision", "{sent}");
                assert!(refusal["error"].is_string(), "{sent}");
            }
            assert_eq!(keeping(&deployments), kept);
            if is_removed {
                // Not even the name is taken.
                assert!(deployments.store.feeds().is_empty());
                assert!(deployments.store.policies().is_empty());
                assert_eq!(live_version(&deployments), None);
            } else {
                assert_eq!(revision_of(&deployments), now);
                assert_eq!(*deployments.store.feeds(), feeds);
                assert_eq!(policy(), before);
            }
        }
    }

    #[tokio::test]
    async fn guarded_requests_go_on_from_the_revision_that_each_answer_has() {
        let (deployments, _) = with_candidate().await;
        let mut seen = revision_of(&deployments).to_string();
        let path = "POST /api/apps/shop/guarded";
        for (operation, body) in [("access", SETTING), ("source", SOURCE)] {
            let sent = format!("{path}/{operation}");
            let (status, answer) = send(&deployments, &sent, &[(SEEN, seen.as_str())], body).await;
            assert_eq!(status, 200, "{operation}: {answer}");
            let next = revision_of(&deployments).to_string();
            assert_eq!(answer["revision"], next, "{operation}");
            assert_ne!(next, seen, "{operation}");
            seen = next;
        }
        follow(&deployments, "flying-dice/shop").await;
        let candidate = push(&deployments, "v2", &script("two")).await;
        seen = revision_of(&deployments).to_string();
        let promotion = promotion_of(&candidate).to_string();
        let sent = format!("{path}/promote");
        let (status, answer) =
            send(&deployments, &sent, &[(SEEN, seen.as_str())], &promotion).await;
        assert_eq!((status, &answer["live"]), (200, &json!("v2")));
        assert_eq!(answer["revision"], revision_of(&deployments).to_string());
        assert_eq!(answer_of(&deployments, "shop").await, b"two");

        seen = revision_of(&deployments).to_string();
        let sent = format!("{path}/invoke");
        let (status, answer) = send(&deployments, &sent, &[(SEEN, seen.as_str())], "{}").await;
        assert_eq!((status, &answer["live"]), (200, &json!(true)));
        // Another version is for `invoke-isolated`.
        let other = r#"{"version":3}"#;
        let (status, _) = send(&deployments, &sent, &[(SEEN, seen.as_str())], other).await;
        assert_eq!(status, 400);

        let sent = format!("{path}/rollback");
        let (status, answer) = send(&deployments, &sent, &[(SEEN, seen.as_str())], other).await;
        assert_eq!((status, &answer["version"]), (200, &json!(3)));
        seen = revision_of(&deployments).to_string();
        let sent = "DELETE /api/apps/shop/guarded";
        let removed = send(&deployments, sent, &[(SEEN, seen.as_str())], "").await;
        assert_eq!(removed, (204, Value::Null));
        assert_eq!(live_version(&deployments), None);
    }

    #[tokio::test]
    async fn a_guarded_sync_takes_no_archive() {
        let (deployments, _) = with_candidate().await;
        let seen = revision_of(&deployments).to_string();
        let feeds = deployments.store.feeds().clone();
        let query = "?repository=flying-dice%2Fshop&asset=shop.tar.gz&tag=v2";
        for (query, body) in [("", "archive"), (query, "archive"), (query, "")] {
            let sent = format!("POST /api/apps/shop/guarded/sync{query}");
            let headers = [(SEEN, seen.as_str())];
            let (status, _) = send(&deployments, &sent, &headers, body).await;
            assert_eq!(status, 400, "{query} {body}");
        }
        assert_eq!(*deployments.store.feeds(), feeds);
        assert_eq!(revision_of(&deployments).to_string(), seen);
    }

    #[tokio::test]
    async fn access_and_source_have_a_revision_only_for_who_asks() {
        let (deployments, _) = with_candidate().await;
        for operation in ["access", "source"] {
            let sent = format!("GET /api/apps/shop/{operation}");
            let (status, plain) = send(&deployments, &sent, &[], "").await;
            assert_eq!(status, 200, "{operation}");
            assert!(plain.get("revision").is_none(), "{operation}");
            let other = send(&deployments, &sent, &[(WANTS, "2")], "").await;
            assert_eq!(other, (200, plain.clone()), "{operation}");
            let (_, mut asked) = send(&deployments, &sent, &[(WANTS, "1")], "").await;
            let revision = asked.as_object_mut().unwrap().remove("revision");
            let expected = json!(revision_of(&deployments).to_string());
            assert_eq!(revision, Some(expected), "{operation}");
            assert_eq!(asked, plain, "{operation}");
        }
        // Changes that name no revision answer as before, also to who asks.
        for (operation, body) in [("access", SETTING), ("source", SOURCE)] {
            let sent = format!("POST /api/apps/shop/{operation}");
            let (status, answer) = send(&deployments, &sent, &[(WANTS, "1")], body).await;
            assert_eq!(status, 200, "{operation}");
            assert!(answer.get("revision").is_none(), "{operation}");
        }

        // A source can still come before the first version.
        let sent = "POST /api/apps/blog/source";
        assert_eq!(send(&deployments, sent, &[], SOURCE).await.0, 200);
        let sent = "GET /api/apps/blog/source";
        let (status, blog) = send(&deployments, sent, &[(WANTS, "1")], "").await;
        assert_eq!((status, blog.get("revision")), (200, Some(&Value::Null)));
        let sent = "DELETE /api/apps/blog";
        assert_eq!(send(&deployments, sent, &[], "").await.0, 204);
        let sent = "DELETE /api/apps/shop";
        assert_eq!(send(&deployments, sent, &[], "").await.0, 204);
        assert_eq!(send(&deployments, sent, &[], "").await.0, 404);
    }

    #[tokio::test]
    async fn each_change_of_a_feed_makes_another_revision_of_the_same_app() {
        let deployments = with_store(Kept::default());
        deploy(&deployments, "shop").await;
        let running = services(&deployments).await;
        let mut seen = vec![revision_of(&deployments)];
        for step in ["source", "push", "other source"] {
            match step {
                "source" => follow(&deployments, "flying-dice/shop").await,
                "push" => {
                    push(&deployments, "v1", &script("one")).await;
                }
                _ => follow(&deployments, "flying-dice/other").await,
            }
            let revision = revision_of(&deployments);
            assert!(!seen.contains(&revision), "{step}");
            seen.push(revision);
        }
        // Nothing is new in this.
        follow(&deployments, "flying-dice/other").await;
        assert_eq!(seen.last(), Some(&revision_of(&deployments)));
        assert!(Arc::ptr_eq(&running, &services(&deployments).await));
    }

    #[tokio::test]
    async fn guarded_changes_do_not_reach_an_app_created_again_before_their_turn() {
        let (deployments, _) = with_candidate().await;
        let shop = Name::new("shop").unwrap();
        let seen = revision_of(&deployments);
        let access = AccessChange::parse(SETTING.as_bytes()).unwrap();
        let source = SourceChange {
            source: Source::new("flying-dice/shop", "shop.tar.gz").unwrap(),
            automatic: true,
            pinned: None,
            resume: false,
        };
        let changing = deployments.changing.lock().await;
        let mut removed = pin!(remove(&deployments, "shop"));
        let mut created = pin!(create(&deployments, "created"));
        let mut changed = pin!(deployments.change_access_seen(&shop, seen, &access));
        let mut followed = pin!(deployments.set_source_seen(&shop, seen, source));
        let mut removed_again = pin!(deployments.remove_seen(&shop, seen));
        assert_waits(removed.as_mut());
        assert_waits(created.as_mut());
        assert_waits(changed.as_mut());
        assert_waits(followed.as_mut());
        assert_waits(removed_again.as_mut());
        drop(changing);
        let ((), created, changed, followed, removed_again) =
            tokio::join!(removed, created, changed, followed, removed_again);
        assert!(created.is_ok());
        assert!(matches!(changed, Err(NotMade::Changed)));
        assert!(matches!(followed, Err(NotMade::Changed)));
        assert!(matches!(removed_again, Err(NotMade::Changed)));
        assert_eq!(answer_of(&deployments, "shop").await, b"created");
        assert!(deployments.store.feeds().is_empty());
    }

    #[tokio::test]
    async fn only_the_first_of_two_guarded_access_changes_at_once_is_made() {
        let deployments = with_manifests(BTreeMap::new()).await;
        let shop = Name::new("shop").unwrap();
        let seen = revision_of(&deployments);
        let [fast, slow] = ["fast", "slow"].map(|mode| {
            let change = json!({ "settings": { "MODE": mode } }).to_string();
            AccessChange::parse(change.as_bytes()).unwrap()
        });
        let changing = deployments.changing.lock().await;
        let mut first = pin!(deployments.change_access_seen(&shop, seen, &fast));
        let mut second = pin!(deployments.change_access_seen(&shop, seen, &slow));
        assert_waits(first.as_mut());
        assert_waits(second.as_mut());
        drop(changing);
        let (first, second) = tokio::join!(first, second);
        let first = first.ok().expect("the first change is refused");
        assert_eq!(first.revision, revision_of(&deployments));
        assert!(matches!(second, Err(NotMade::Changed)));
        assert_eq!(answer_of(&deployments, "shop").await, b"fast");
    }

    #[tokio::test]
    async fn a_release_is_not_promoted_or_noted_after_another_change() {
        let (deployments, candidate) = with_candidate().await;
        let shop = Name::new("shop").unwrap();
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        let promotion = Promotion {
            source: Source::new("flying-dice/shop", "shop.tar.gz").unwrap(),
            tag: text(&candidate["candidate"]["tag"]),
            sha256: text(&candidate["candidate"]["sha256"]),
            grant: BTreeSet::from([Capability::Legacy]),
        };
        let seen = revision_of(&deployments);
        let before = deployments.store.feeds()[&shop].0.clone();
        let kept = keeping(&deployments);
        let withdrawal = AccessChange::parse(br#"{"withdraw":["legacy"]}"#).unwrap();
        let changing = deployments.changing.lock().await;
        let mut changed = pin!(deployments.change_access(&shop, &withdrawal));
        let mut promoted = pin!(deployments.promote_seen(&shop, seen, promotion));
        // As after a fetch during which the access has changed.
        let fetched = Err(feed::Problem::SyncFailed);
        let mut synced = pin!(deployments.receive_seen(&shop, seen, &before, fetched));
        assert_waits(changed.as_mut());
        assert_waits(promoted.as_mut());
        assert_waits(synced.as_mut());
        drop(changing);
        let (changed, promoted, synced) = tokio::join!(changed, promoted, synced);
        assert!(changed.is_ok());
        assert!(matches!(promoted, Err(NotMade::Changed)));
        assert!(matches!(synced, Err(NotMade::Changed)));
        assert_eq!(keeping(&deployments), kept);
        assert_eq!(deployments.store.feeds()[&shop].0, before);

        // With the current one it is noted, and that is a change too.
        let seen = revision_of(&deployments);
        let fetched = Err(feed::Problem::SyncFailed);
        let synced = deployments.receive_seen(&shop, seen, &before, fetched);
        let (summary, revision) = synced.await.ok().expect("nothing is noted");
        assert_eq!(summary["problem"], "sync_failed");
        assert_eq!(revision, Some(revision_of(&deployments)));
        assert_ne!(revision, Some(seen));
    }

    #[tokio::test]
    async fn a_guarded_source_is_not_for_an_app_that_only_the_server_still_has() {
        // As after a removal that the store has made without an answer.
        let deployments = with_store(Kept::default());
        let gone = Name::new("gone").unwrap();
        let apps = &deployments.apps;
        apps.set(gone.clone(), Version::FIRST, State::Failed);
        let seen = apps.get(&gone).unwrap().revision;
        let source = SourceChange {
            source: Source::new("flying-dice/shop", "shop.tar.gz").unwrap(),
            automatic: false,
            pinned: None,
            resume: false,
        };
        let followed = deployments.set_source_seen(&gone, seen, source).await;
        assert!(matches!(followed, Err(NotMade::Changed)));
        assert!(deployments.store.feeds().is_empty());
        let access = AccessChange::parse(SETTING.as_bytes()).unwrap();
        let changed = deployments.change_access_seen(&gone, seen, &access).await;
        assert!(matches!(changed, Err(NotMade::Changed)));
    }

    #[tokio::test]
    async fn a_change_that_the_store_may_have_made_makes_another_revision() {
        for (failure, is_renewed) in [
            (NotStored::Failed as fn(AnyError) -> NotStored, false),
            (NotStored::Unsure, true),
        ] {
            let deployments = with_store(Kept {
                names: Some(&["shop"]),
                failure: Some(failure),
                ..Kept::default()
            });
            assert!(deployments.restore().await.is_ok());
            answer_of(&deployments, "shop").await;
            let seen = revision_of(&deployments);
            assert!(roll_back(&deployments, 3).await.is_err());
            assert_eq!(revision_of(&deployments) != seen, is_renewed);
        }
    }

    #[tokio::test]
    async fn only_names_that_cannot_be_read_stop_the_start() {
        let unreadable = with_store(Kept::default());
        assert!(unreadable.restore().await.is_err());
        let empty = restoring(&[], "").await;
        assert!(empty.apps.list().is_empty());
    }
}
