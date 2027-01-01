//! Deploys the releases that an app follows. [`Feed`] decides which one may take over, and the [`Policy`] of the app what it gets.
//!
//! An update that nobody has promoted never changes the policy, so that it cannot bring back what an operator has withdrawn. What is wrong with a release is
//! in the log of the server, and operators get a fixed text or the `problem` of the feed.

use std::{
    collections::BTreeSet,
    io::{self, Write},
    mem,
    sync::Arc,
};

use serde_json::Value;
use tokio::{sync::Semaphore, task::spawn_blocking};

use super::{Deployments, NotDeployed, NotMade, NotStored, Revisions, Store};
use crate::{
    app::{App, Name, Version},
    apps::{NotStarted, Revision},
    body::Body,
    feed::{Feed, Grants, Problem, Refusal},
    github::{Release, Source},
    invoke::TestRequest,
    logs::Reason,
    policy::{Capability, Policy, PolicyError},
    running::NotServing,
};

/// One at a time, until its release is staged. So no more than one archive is in memory for this, and a slow answer about an old release cannot come after a
/// newer one.
static FETCHES: Semaphore = Semaphore::const_new(1);
/// For one sync, if the feed changes while it fetches.
const MOST_FETCHES: usize = 2;

/// As [`Feed::summary`] has it.
const MORE_GRANTS: &str = "more_grants";

const BAD_ARCHIVE: &str =
    "the archive of the release is no app that can run here. The log of the server has the details";
const DID_NOT_START: &str = "the release does not start. The log of the server has the details";
const OTHER_GRANTS: &str = "`grant` has to name exactly what the candidate asks for";

/// All that an operator decides about a source.
pub struct SourceChange {
    pub source: Source,
    pub automatic: bool,
    pub pinned: Option<String>,
    /// Ends the pause after a rollback.
    pub resume: bool,
}

/// What an operator has seen of the candidate, and approves.
pub struct Promotion {
    /// Another one can have the same content under the same tag, but its later releases are not what was approved.
    pub source: Source,
    pub tag: String,
    pub sha256: String,
    /// Exactly what the candidate asks for.
    pub grant: BTreeSet<Capability>,
}

pub enum NotReleased {
    NoSource,
    Refused(Refusal),
    NotDeployed(NotDeployed),
}

impl From<Refusal> for NotReleased {
    fn from(problem: Refusal) -> Self {
        Self::Refused(problem)
    }
}

impl From<NotDeployed> for NotReleased {
    fn from(problem: NotDeployed) -> Self {
        Self::NotDeployed(problem)
    }
}

impl From<NotStored> for NotReleased {
    fn from(problem: NotStored) -> Self {
        Self::NotDeployed(NotDeployed::NotStored(problem))
    }
}

/// Only for the answer to the operator, so `problem` must have nothing from a release in it. The logs of the app have the actual reason.
fn unusable(problem: &str) -> NotReleased {
    let problem = problem.to_owned();
    let failure = Reason::InvalidApp.into();
    NotDeployed::DoesNotRun(NotServing { problem, failure }).into()
}

/// What the store has for an app.
struct Kept {
    feed: Feed,
    /// Of the candidate.
    archive: Option<Vec<u8>>,
}

impl Kept {
    /// Moves the archive out.
    fn take_candidate(&mut self) -> Result<Release, NotReleased> {
        let candidate = self.feed.candidate().ok_or(Refusal::NoCandidate)?;
        let tag = candidate.tag.clone();
        let archive = self.archive.take().ok_or(Refusal::NoCandidate)?;
        Ok(Release { tag, archive })
    }
}

/// What operators see of a feed, with the revision that the app has with it. `None` if the app has no version yet.
pub type SeenFeed = (Value, Option<Revision>);

/// A release whose archive is an app.
pub(super) struct Arrived {
    app: App,
    release: Release,
}

impl<S: Store> Deployments<S> {
    pub async fn source(&self, name: &Name) -> Result<Value, NotReleased> {
        let _changing = self.changing.lock().await;
        let feed = self.kept(name).await?.feed;
        self.summary_of(name, &feed).await
    }

    /// Like [`Self::source`]. No change comes between the two that this gives.
    pub async fn source_with_revision(&self, name: &Name) -> Result<SeenFeed, NotReleased> {
        let _changing = self.changing.lock().await;
        let feed = self.kept(name).await?.feed;
        let summary = self.summary_of(name, &feed).await?;
        Ok((summary, self.revision(name)))
    }

    /// Deploys nothing: a candidate that may take over now does so with the next notification of it, because there can be a newer one.
    pub async fn set_source(
        &self,
        name: &Name,
        change: SourceChange,
    ) -> Result<Value, NotReleased> {
        let _changing = self.changing.lock().await;
        self.set_source_now(name, change).await
    }

    /// Like [`Self::set_source`], but only if the app has the revision `seen` once it is the turn of this change. So it never takes a name that is free.
    pub async fn set_source_seen(
        &self,
        name: &Name,
        seen: Revision,
        change: SourceChange,
    ) -> Result<SeenFeed, NotMade<NotReleased>> {
        let _changing = self.changing.lock().await;
        if !self.is_seen(name, seen) {
            return Err(NotMade::Changed);
        }
        let policy = self.policy_before(name).await.map_err(NotReleased::from)?;
        // Then only the store has removed the app, and has not confirmed that.
        if policy.is_none() {
            return Err(NotMade::Changed);
        }
        let summary = self.set_source_now(name, change).await?;
        Ok((summary, self.revision(name)))
    }

    /// The caller holds `changing`.
    async fn set_source_now(
        &self,
        name: &Name,
        change: SourceChange,
    ) -> Result<Value, NotReleased> {
        let mut before = None;
        let (mut feed, archive) = match self.kept(name).await {
            Ok(kept) => {
                before = Some(kept.feed.clone());
                (kept.feed, kept.archive)
            }
            Err(NotReleased::NoSource) => {
                let mut feed = Feed::new(change.source.clone(), change.automatic);
                if let Some(grants) = self.live_grants(name).await? {
                    feed.set_baseline(grants);
                }
                (feed, None)
            }
            Err(problem) => return Err(problem),
        };
        let is_other = change.source != *feed.wanted().0;
        feed.change_source(change.source);
        if is_other {
            self.restore_live(name, &mut feed).await?;
        }
        feed.set_automatic(change.automatic);
        feed.pin(change.pinned.as_deref())?;
        if change.resume {
            feed.resume();
        }
        let archive = archive.filter(|_| feed.candidate().is_some());
        let put = self.put_feed(name, before.as_ref(), &feed, archive.as_deref());
        put.await?;
        self.summary_of(name, &feed).await
    }

    /// Like [`Store::put_feed`]. The app gets another revision unless the feed is still as `before`, so that nobody goes on from what they have seen of it.
    /// The caller holds `changing`.
    async fn put_feed(
        &self,
        name: &Name,
        before: Option<&Feed>,
        feed: &Feed,
        archive: Option<&[u8]>,
    ) -> Result<(), NotStored> {
        let put = self.store.put_feed(name, feed, archive).await;
        // If the store is not sure, it can have the new one.
        let may_be_there = !matches!(put, Err(NotStored::Failed(_)));
        if may_be_there && before != Some(feed) {
            self.apps.renew_revision(name);
        }
        put
    }

    /// Fetches the release that the feed wants. If that fails, only the `problem` of the feed says so.
    pub async fn sync(&self, name: &Name) -> Result<Value, NotReleased> {
        // It is never closed.
        let _turn = FETCHES.acquire().await;
        let mut before = self.kept(name).await?.feed;
        for _ in 0..MOST_FETCHES {
            // Changes of this and other apps go on meanwhile.
            let arrived = fetch(name, &before).await;
            let mut revisions = self.changing.lock().await;
            let kept = self.kept(name).await?;
            if has_moved(&before, &kept.feed) {
                before = kept.feed;
                continue;
            }
            let (source, _) = before.wanted();
            return match arrived {
                Ok(arrived) => {
                    self.receive(&mut revisions, name, kept, source, arrived)
                        .await
                }
                Err(problem) => self.note_problem(name, kept, source, problem).await,
            };
        }
        let _changing = self.changing.lock().await;
        let kept = self.kept(name).await?;
        let (source, _) = before.wanted();
        self.note_problem(name, kept, source, Problem::SyncFailed)
            .await
    }

    /// Like [`Self::sync`], but only if the app has the revision `seen` before and after the release is fetched. So it fetches only once: what would make
    /// another attempt worthwhile is a change.
    pub async fn sync_seen(
        &self,
        name: &Name,
        seen: Revision,
    ) -> Result<SeenFeed, NotMade<NotReleased>> {
        // It is never closed.
        let _turn = FETCHES.acquire().await;
        if !self.is_seen(name, seen) {
            return Err(NotMade::Changed);
        }
        let before = self.kept(name).await?.feed;
        let arrived = fetch(name, &before).await;
        self.receive_seen(name, seen, &before, arrived).await
    }

    /// Takes what was fetched for the feed `before`, if nothing has changed since.
    pub(super) async fn receive_seen(
        &self,
        name: &Name,
        seen: Revision,
        before: &Feed,
        arrived: Result<Arrived, Problem>,
    ) -> Result<SeenFeed, NotMade<NotReleased>> {
        let mut revisions = self.changing.lock().await;
        if !self.is_seen(name, seen) {
            return Err(NotMade::Changed);
        }
        let kept = self.kept(name).await?;
        // Each change of the feed here makes another revision, but the store can have one that it did not confirm.
        if has_moved(before, &kept.feed) {
            return Err(NotMade::Changed);
        }
        let (source, _) = before.wanted();
        let summary = match arrived {
            Ok(arrived) => {
                self.receive(&mut revisions, name, kept, source, arrived)
                    .await?
            }
            Err(problem) => self.note_problem(name, kept, source, problem).await?,
        };
        Ok((summary, self.revision(name)))
    }

    /// Takes a release that was sent, as from CI. `archive` holds its room until this ends.
    pub async fn push(
        &self,
        name: &Name,
        source: Source,
        tag: String,
        mut archive: Body,
    ) -> Result<Value, NotReleased> {
        let mut revisions = self.changing.lock().await;
        let kept = self.kept(name).await?;
        // Before the archive is read, so that one that nobody wants leaves no problem in the feed.
        let (wanted, pinned) = kept.feed.wanted();
        if source != *wanted {
            return Err(Refusal::OtherSource.into());
        }
        if pinned.is_some_and(|pinned| pinned != tag) {
            return Err(Refusal::OtherTag.into());
        }
        let release = Release {
            tag,
            archive: mem::take(&mut archive.content),
        };
        let Some(arrived) = unpack(name, release).await else {
            self.note_problem(name, kept, &source, Problem::BadArchive)
                .await?;
            return Err(unusable(BAD_ARCHIVE));
        };
        self.receive(&mut revisions, name, kept, &source, arrived)
            .await
    }

    /// Lets the candidate answer one request. It runs beside the live version, and has neither the data nor the settings and secrets of the app.
    pub async fn preview(&self, name: &Name, test: TestRequest) -> Result<Value, NotReleased> {
        // Before the other lock, as for all tests. It is never closed.
        let place = self.tests.clone().acquire_owned().await;
        let changing = self.changing.lock().await;
        let mut kept = self.kept(name).await?;
        let release = kept.take_candidate()?;
        let arrived = unpack(name, release).await;
        // Without the archive, which nothing needs while the app runs.
        let (app, tag) = arrived
            .map(|arrived| (arrived.app, arrived.release.tag))
            .ok_or_else(|| unusable(BAD_ARCHIVE))?;
        // A candidate has no version yet.
        let started = self.apps.start_to_test(Arc::new(app), Version::FIRST).await;
        drop(changing);
        let running = started.map_err(|problem| match problem {
            NotStarted::Database(_, error) => NotReleased::from(NotStored::Failed(error)),
            problem => {
                log(&problem.to_string());
                unusable(DID_NOT_START)
            }
        })?;
        let mut answer = test.send(&running).await;
        // The next one starts only once this was told to end.
        drop(running);
        drop(place);
        answer["tag"] = tag.into();
        let candidate = kept.feed.candidate();
        answer["sha256"] = candidate.map(|it| it.sha256.as_str()).into();
        Ok(answer)
    }

    /// Makes the candidate live, if it is the one that the operator has seen, with all that it asks for. Only this grants anything, and only once the
    /// candidate is live.
    pub async fn promote(&self, name: &Name, promotion: Promotion) -> Result<Value, NotReleased> {
        let mut revisions = self.changing.lock().await;
        self.promote_now(&mut revisions, name, promotion).await
    }

    /// Like [`Self::promote`], but only if the app has the revision `seen` once it is the turn of this change. So it is never the first version of an app.
    pub async fn promote_seen(
        &self,
        name: &Name,
        seen: Revision,
        promotion: Promotion,
    ) -> Result<SeenFeed, NotMade<NotReleased>> {
        let mut revisions = self.changing.lock().await;
        if !self.is_seen(name, seen) {
            return Err(NotMade::Changed);
        }
        let summary = self.promote_now(&mut revisions, name, promotion).await?;
        Ok((summary, self.revision(name)))
    }

    /// The caller holds `changing`, which has `revisions`.
    async fn promote_now(
        &self,
        revisions: &mut Revisions,
        name: &Name,
        promotion: Promotion,
    ) -> Result<Value, NotReleased> {
        let Promotion {
            source,
            tag,
            sha256,
            grant,
        } = promotion;
        let mut kept = self.kept(name).await?;
        if source != *kept.feed.wanted().0 {
            return Err(Refusal::OtherSource.into());
        }
        // Only in memory, so that no approval outlasts a failure.
        kept.feed.promote(&tag, &sha256)?;
        let release = kept.take_candidate()?;
        let arrived = unpack(name, release).await;
        let Arrived { app, release } = arrived.ok_or_else(|| unusable(BAD_ARCHIVE))?;
        let requested = Capability::requested_by(&app);
        let missing: BTreeSet<_> = requested.difference(&grant).copied().collect();
        if !missing.is_empty() {
            return Err(NotDeployed::NotAllowed(PolicyError::NotGranted(missing)).into());
        }
        if grant != requested {
            return Err(unusable(OTHER_GRANTS));
        }
        let policy = self.policy_before(name).await?;
        let mut policy = policy.unwrap_or_else(|| Policy::new(name.clone()));
        policy.approve(&grant);
        let archive = Some(release.archive.as_slice());
        let feed = self
            .go_live(revisions, name, &kept.feed, archive, app, &policy)
            .await?;
        // It is gone once it is live.
        if feed.candidate().is_some() {
            return Err(unusable(DID_NOT_START));
        }
        Ok(summary(&feed, Some(&policy)))
    }

    async fn kept(&self, name: &Name) -> Result<Kept, NotReleased> {
        let kept = self.store.feed(name).await.map_err(NotStored::Failed)?;
        let (feed, archive) = kept.ok_or(NotReleased::NoSource)?;
        Ok(Kept { feed, archive })
    }

    /// Fails with the [`Refusal`] that [`Store::make_live`] would give for this version, before anything starts. The caller holds `changing`.
    pub(super) async fn check_rollback(
        &self,
        name: &Name,
        version: Version,
    ) -> Result<(), NotStored> {
        let release = self.store.version_release(name, version).await;
        let Some(release) = release.map_err(NotStored::Failed)? else {
            return Ok(());
        };
        let kept = self.store.feed(name).await.map_err(NotStored::Failed)?;
        let Some((mut feed, _)) = kept else {
            return Ok(());
        };
        // Only in memory. The grants do not matter for the refusal.
        let release = release.within(feed.wanted().0);
        feed.rolled_back(release, Grants::default())
            .map_err(|refusal| NotStored::Failed(refusal.into()))
    }

    /// For a feed that has just got another source: the live version can be a release of that one. This approves nothing. The caller holds `changing`.
    async fn restore_live(&self, name: &Name, feed: &mut Feed) -> Result<(), NotReleased> {
        let Some(version) = self.apps.get(name).map(|live| live.version) else {
            return Ok(());
        };
        let release = self.store.version_release(name, version).await;
        let release = release.map_err(NotStored::Failed)?;
        let release = release
            .as_ref()
            .and_then(|release| release.within(feed.wanted().0));
        if let Some((tag, Some(sha256))) = release {
            feed.restore_live(tag, sha256)?;
        }
        Ok(())
    }

    /// What the live version asks for, for the first feed of an app. `None` if there is no such version. The caller holds `changing`.
    async fn live_grants(&self, name: &Name) -> Result<Option<Grants>, NotReleased> {
        let Some(version) = self.apps.get(name).map(|live| live.version) else {
            return Ok(None);
        };
        let live = self.store.load(name, version).await;
        let Some(live) = live.map_err(NotStored::Failed)? else {
            return Ok(None);
        };
        let grants = grants_of(&Capability::requested_by(&live));
        let grants = grants.map_err(|problem| NotStored::Failed(problem.into()))?;
        Ok(Some(grants))
    }

    /// The caller holds `changing`, because this can keep the first policy of an app.
    async fn summary_of(&self, name: &Name, feed: &Feed) -> Result<Value, NotReleased> {
        let policy = self.policy_before(name).await?;
        Ok(summary(feed, policy.as_ref()))
    }

    /// The live version and the candidate stay. The caller holds `changing`.
    async fn note_problem(
        &self,
        name: &Name,
        mut kept: Kept,
        source: &Source,
        problem: Problem,
    ) -> Result<Value, NotReleased> {
        let before = kept.feed.clone();
        kept.feed.failed(source, problem);
        let archive = kept.archive.as_deref();
        self.put_feed(name, Some(&before), &kept.feed, archive)
            .await?;
        self.summary_of(name, &kept.feed).await
    }

    /// Stages a release, and deploys it if nothing holds it. Another candidate that waits is not deployed here. The caller holds `changing`, which has
    /// `revisions`, and has read `kept` since.
    async fn receive(
        &self,
        revisions: &mut Revisions,
        name: &Name,
        kept: Kept,
        source: &Source,
        arrived: Arrived,
    ) -> Result<Value, NotReleased> {
        let Kept { mut feed, archive } = kept;
        let Arrived { app, release } = arrived;
        let before = feed.clone();
        let requested = Capability::requested_by(&app);
        let grants = grants_of(&requested).map_err(|_| unusable(BAD_ARCHIVE))?;
        if let Err(refusal) = feed.stage(source, &release, grants) {
            if feed != before {
                let put = self.put_feed(name, Some(&before), &feed, archive.as_deref());
                put.await?;
            }
            return Err(refusal.into());
        }
        // Then it also has the same content, which `stage` checks.
        let is_candidate = feed.candidate().is_some_and(|it| it.tag == release.tag);
        let archive = if is_candidate {
            Some(release.archive)
        } else {
            archive
        };
        let policy = self.policy_before(name).await?;
        let is_due = is_candidate && feed.ready().is_some();
        // The feed has the grants as of the last release. An operator can have withdrawn some since.
        let allowing = policy.as_ref().filter(|&policy| {
            let mut requested = requested.iter();
            is_due && requested.all(|&capability| policy.is_granted(capability))
        });
        let Some(allowing) = allowing else {
            if feed != before {
                let put = self.put_feed(name, Some(&before), &feed, archive.as_deref());
                put.await?;
            }
            return Ok(summary(&feed, policy.as_ref()));
        };
        let live = self
            .go_live(revisions, name, &feed, archive.as_deref(), app, allowing)
            .await;
        match live {
            Ok(feed) => Ok(summary(&feed, Some(allowing))),
            Err(problem) => {
                // So that operators see the candidate, if a secret or a database cannot be read. If the store is not sure, it can have the newer feed, which
                // must stay.
                let is_unsure = matches!(
                    problem,
                    NotReleased::NotDeployed(NotDeployed::NotStored(NotStored::Unsure(_)))
                );
                if !is_unsure {
                    let put = self.put_feed(name, Some(&before), &feed, archive.as_deref());
                    // The first problem says more than that this fails too.
                    let _ = put.await;
                }
                Err(problem)
            }
        }
    }

    /// Deploys the candidate, which has to be ready, and gives the feed as it is then. The store gets it together with the version and the policy, so that no
    /// restart deploys the release again. If it does not start, the live version and its policy stay, and the candidate is still in the feed.
    async fn go_live(
        &self,
        revisions: &mut Revisions,
        name: &Name,
        feed: &Feed,
        archive: Option<&[u8]>,
        app: App,
        policy: &Policy,
    ) -> Result<Feed, NotReleased> {
        let tag = feed.ready().ok_or(Refusal::NoCandidate)?.tag.as_str();
        let mut live = feed.clone();
        live.activated(tag)?;
        let (source, _) = feed.wanted();
        let release = Some((&live, source, tag));
        let taken_over = self.take_over(revisions, app, policy, None, release).await;
        let Err(problem) = taken_over else {
            return Ok(live);
        };
        self.note_failure(name, None, problem.failure());
        if !matches!(problem, NotDeployed::DoesNotRun(_)) {
            return Err(problem.into());
        }
        log(&problem.describe(name));
        let mut failed = feed.clone();
        failed.did_not_start(tag)?;
        // The store can have neither `feed` nor this one yet.
        self.put_feed(name, None, &failed, archive).await?;
        Ok(failed)
    }
}

fn grants_of(requested: &BTreeSet<Capability>) -> Result<Grants, String> {
    Grants::new(requested.iter().map(Capability::to_string))
}

/// Holds no lock of the apps.
async fn fetch(name: &Name, feed: &Feed) -> Result<Arrived, Problem> {
    let (source, pinned) = feed.wanted();
    let release = source.fetch(pinned).await.map_err(|problem| {
        log(&format!("{name}: {problem}"));
        Problem::SyncFailed
    })?;
    unpack(name, release).await.ok_or(Problem::BadArchive)
}

/// `None` if it is no app. Then the log says why.
async fn unpack(name: &Name, release: Release) -> Option<Arrived> {
    let of = name.clone();
    let unpacked = spawn_blocking(move || {
        let app = App::from_archive(of, &release.archive)?;
        Ok::<_, String>(Arrived { app, release })
    });
    let unpacked = unpacked.await;
    let unpacked = unpacked.unwrap_or_else(|error| Err(format!("{name}: {error}")));
    unpacked.map_err(|problem| log(&problem)).ok()
}

/// Goes on if nobody can read it.
fn log(problem: &str) {
    let _ = writeln!(io::stderr(), "{problem}");
}

/// Whether what was fetched for `before` can be wrong or old for `now`: the source or the pin is another one, or another release came or became live.
fn has_moved(before: &Feed, now: &Feed) -> bool {
    let live = |feed: &Feed| feed.summary()["live"].clone();
    before.wanted() != now.wanted()
        || before.candidate() != now.candidate()
        || live(before) != live(now)
}

/// Like [`Feed::summary`], and a candidate is also held for what the policy of the app does not grant now. Without a policy, or if this server does not know
/// a name, nothing grants it.
fn summary(feed: &Feed, policy: Option<&Policy>) -> Value {
    let mut summary = feed.summary();
    let Some(candidate) = feed.candidate() else {
        return summary;
    };
    let is_missing = |name: &&str| {
        let granted = policy.zip(Capability::parse(name));
        !granted.is_some_and(|(policy, capability)| policy.is_granted(capability))
    };
    let missing: Vec<_> = candidate.grants().names().filter(is_missing).collect();
    if missing.is_empty() {
        return summary;
    }
    let needed = feed.needed_grants();
    let needed: BTreeSet<_> = needed.names().chain(missing).collect();
    let view = &mut summary["candidate"];
    view["new_grants"] = needed.into_iter().collect();
    if let Some(holds) = view["held_for"].as_array_mut()
        && !holds.iter().any(|hold| hold == MORE_GRANTS)
    {
        holds.push(MORE_GRANTS.into());
    }
    summary
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::github;

    const HTTP: &str = "@neocloud/http";
    const KV: &str = "@neocloud/kv";

    fn source() -> Source {
        Source::new("flying-dice/shop", "shop.tar.gz").unwrap()
    }

    fn stage(feed: &mut Feed, tag: &str) {
        let release = Release {
            tag: tag.to_owned(),
            archive: tag.as_bytes().to_vec(),
        };
        let grants = Grants::new([HTTP, KV]).unwrap();
        assert!(feed.stage(&source(), &release, grants).is_ok());
    }

    /// Automatic, with `v1` live and `v2` as the candidate.
    fn feed() -> Feed {
        let mut feed = Feed::new(source(), true);
        stage(&mut feed, "v1");
        feed.promote("v1", &github::hash(b"v1")).unwrap();
        feed.activated("v1").unwrap();
        stage(&mut feed, "v2");
        feed
    }

    fn policy(names: &[&str]) -> Policy {
        let names = names.iter().map(|name| Capability::parse(name).unwrap());
        let mut policy = Policy::new(Name::new("shop").unwrap());
        policy.approve(&names.collect());
        policy
    }

    #[test]
    fn only_what_the_policy_has_now_is_granted() {
        let [http, kv] = [HTTP, KV].map(|name| Capability::parse(name).unwrap());
        let mut policy = policy(&[HTTP, KV]);
        assert!(policy.is_granted(http) && policy.is_granted(kv));
        policy.withdraw(&BTreeSet::from([kv]));
        assert!(policy.is_granted(http) && !policy.is_granted(kv));
        let undecided = Policy::new(Name::new("shop").unwrap());
        assert!(!undecided.is_granted(http));
    }

    #[test]
    fn a_withdrawn_grant_is_shown_as_a_hold() {
        let feed = feed();
        // The feed alone would let it take over.
        assert!(feed.ready().is_some());
        assert_eq!(summary(&feed, Some(&policy(&[HTTP, KV]))), feed.summary());
        let held = summary(&feed, Some(&policy(&[HTTP])));
        assert_eq!(held["candidate"]["held_for"], json!([MORE_GRANTS]));
        assert_eq!(held["candidate"]["new_grants"], json!([KV]));
        assert_eq!(held["live"], "v1");
    }

    #[test]
    fn a_hold_is_named_once() {
        let mut feed = Feed::new(source(), true);
        stage(&mut feed, "v1");
        let held = summary(&feed, None);
        assert_eq!(
            held["candidate"]["held_for"],
            json!(["new_source", MORE_GRANTS])
        );
        assert_eq!(held["candidate"]["new_grants"], json!([HTTP, KV]));
    }

    #[test]
    fn a_fetch_is_old_once_the_source_or_a_release_changes() {
        let before = feed();
        let changed = |change: fn(&mut Feed)| {
            let mut feed = before.clone();
            change(&mut feed);
            has_moved(&before, &feed)
        };
        assert!(!changed(|_| {}));
        assert!(!changed(|feed| feed.failed(&source(), Problem::SyncFailed)));
        assert!(!changed(|feed| feed.set_automatic(false)));
        assert!(changed(|feed| feed.pin(Some("v2")).unwrap()));
        assert!(changed(|feed| stage(feed, "v3")));
        assert!(changed(|feed| feed.activated("v2").unwrap()));
        assert!(changed(|feed| {
            let other = Source::new("flying-dice/other", "shop.tar.gz").unwrap();
            feed.change_source(other);
        }));
    }
}
