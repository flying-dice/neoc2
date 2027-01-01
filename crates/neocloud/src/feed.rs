//! Where the releases of an app come from, and which of them may take over from the live one.
//!
//! This only decides. Its caller fetches, keeps and deploys, and holds one lock for the app from [`Feed::ready`] until
//! [`Feed::activated`] or [`Feed::did_not_start`] is stored. The store has to keep the deployed version and the feed in one
//! transaction, or else a restart between them deploys the release again.

use std::{collections::BTreeSet, error::Error, fmt};

use serde_json::{Value, json};

use crate::{
    github::{self, Release, Source},
    manifest,
};

/// Of the stored JSON.
const FORMAT: u64 = 1;
/// Releases that are remembered. Of more, the oldest is forgotten, and would count as new.
const MOST_SEEN: usize = 256;
/// What an app without a manifest has, in place of single modules.
pub const LUTE: &str = "legacy";

/// What an app may use: modules that a manifest can name, [`manifest::REGISTRY`] and [`LUTE`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Grants(BTreeSet<String>);

impl Grants {
    pub fn new(names: impl IntoIterator<Item = impl AsRef<str>>) -> Result<Self, String> {
        let names = names.into_iter().map(|name| {
            let name = name.as_ref();
            let is_known = manifest::is_offered(name) || [manifest::REGISTRY, LUTE].contains(&name);
            is_known
                .then(|| name.to_owned())
                .ok_or_else(|| "there is no such grant".to_owned())
        });
        names.collect::<Result<_, _>>().map(Self)
    }

    /// In alphabetical order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }

    fn beyond(&self, others: &Self) -> Self {
        Self(self.0.difference(&others.0).cloned().collect())
    }
}

/// What went wrong last. It has no text from outside, so that operators can see it as it is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Problem {
    SyncFailed,
    /// The archive is no app.
    BadArchive,
    /// A release came again with another content.
    TagReplaced,
    DidNotStart,
}

impl Problem {
    const ALL: [Self; 4] = [
        Self::SyncFailed,
        Self::BadArchive,
        Self::TagReplaced,
        Self::DidNotStart,
    ];

    fn code(self) -> &'static str {
        match self {
            Self::SyncFailed => "sync_failed",
            Self::BadArchive => "bad_archive",
            Self::TagReplaced => "tag_replaced",
            Self::DidNotStart => "did_not_start",
        }
    }
}

/// Why a candidate waits for an operator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Hold {
    /// No release of this source was promoted yet.
    NewSource,
    /// Updates are manual, or a newer release came before this one could return.
    Manual,
    /// An operator went back to another version.
    RolledBack,
    /// It asks for more than the live version has.
    MoreGrants,
    /// It was live before, or did not start.
    TriedBefore,
}

impl Hold {
    fn code(self) -> &'static str {
        match self {
            Self::NewSource => "new_source",
            Self::Manual => "manual",
            Self::RolledBack => "rolled_back",
            Self::MoreGrants => "more_grants",
            Self::TriedBefore => "tried_before",
        }
    }
}

/// Why a call changed neither the candidate nor the live release.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    OtherSource,
    BadTag,
    OtherTag,
    TagReplaced,
    TooLarge,
    NoCandidate,
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::OtherSource => "the release is not from the source of this app",
            Self::BadTag => github::UNUSABLE_TAG,
            Self::OtherTag => "the app is pinned to another release",
            Self::TagReplaced => "the release came before with another content",
            Self::TooLarge => "the archive of the release is too large",
            Self::NoCandidate => "this release is not the one that waits",
        })
    }
}

impl Error for Refusal {}

#[derive(Debug, Eq, PartialEq)]
pub enum Staged {
    /// It is the candidate now, and its archive has to be kept in place of the one before.
    New,
    /// Nothing is to be done.
    Repeated,
}

/// The one release that waits. Its archive is kept beside the feed, and goes whenever a change leaves no candidate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Candidate {
    pub tag: String,
    pub sha256: String,
    grants: Grants,
    /// By an operator, for exactly this content.
    approved: bool,
}

impl Candidate {
    /// All that it asks for.
    pub fn grants(&self) -> &Grants {
        &self.grants
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Seen {
    tag: String,
    sha256: String,
    /// Whether it was live or did not start. It never becomes live again without an operator.
    tried: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Feed {
    source: Source,
    pinned: Option<String>,
    automatic: bool,
    /// Whether an operator has promoted a release of this source.
    trusted: bool,
    /// Since a rollback.
    paused: bool,
    /// The tag of the live version, if it is a release of this source.
    live: Option<String>,
    /// Those of the live version.
    grants: Grants,
    candidate: Option<Candidate>,
    /// Of this source, the oldest first.
    seen: Vec<Seen>,
    /// The tag of an untried candidate that a pin dropped. It can come back without a pin, also if a pinned release came since.
    dropped: Option<String>,
    problem: Option<Problem>,
}

impl Feed {
    pub fn new(source: Source, automatic: bool) -> Self {
        Self {
            source,
            pinned: None,
            automatic,
            trusted: false,
            paused: false,
            live: None,
            grants: Grants::default(),
            candidate: None,
            seen: Vec::new(),
            dropped: None,
            problem: None,
        }
    }

    /// What [`Source::fetch`] takes.
    pub fn wanted(&self) -> (&Source, Option<&str>) {
        (&self.source, self.pinned.as_deref())
    }

    /// Takes a release that was fetched or uploaded from `source`. `grants` are those of the app in its archive.
    pub fn stage(
        &mut self,
        source: &Source,
        release: &Release,
        grants: Grants,
    ) -> Result<Staged, Refusal> {
        let tag = &release.tag;
        if *source != self.source {
            return Err(Refusal::OtherSource);
        }
        if !github::is_tag(tag) {
            return Err(Refusal::BadTag);
        }
        if self.pinned.as_ref().is_some_and(|pinned| pinned != tag) {
            return Err(Refusal::OtherTag);
        }
        if release.archive.len() as u64 > github::LARGEST_ARCHIVE {
            return Err(Refusal::TooLarge);
        }
        let sha256 = github::hash(&release.archive);
        let seen = self.seen(tag).cloned();
        if seen.as_ref().is_some_and(|seen| seen.sha256 != sha256) {
            self.problem = Some(Problem::TagReplaced);
            return Err(Refusal::TagReplaced);
        }
        let is_waiting = self.candidate.as_ref().is_some_and(|it| it.tag == *tag);
        let is_live = self.live.as_ref() == Some(tag);
        // One that a pin has dropped does not displace another one that still waits to be tried, even if it is the newest.
        let can_return = if self.dropped.as_ref() == Some(tag) {
            self.untried_candidate().is_none()
        } else {
            self.is_newest(tag)
        };
        // Only an operator who pins such a release can want it again.
        let is_over =
            self.pinned.is_none() && seen.as_ref().is_some_and(|seen| seen.tried || !can_return);
        if is_waiting || is_live || is_over {
            // The sync has worked, but that does not make a candidate start. Stored feeds can have the problem without one.
            let has_candidate = self.candidate.is_some();
            self.problem
                .take_if(|it| *it != Problem::DidNotStart || !has_candidate);
            return Ok(Staged::Repeated);
        }
        if seen.is_none() {
            if self.pinned.is_none() {
                self.dropped = None;
            }
            self.remember(tag, &sha256);
        }
        self.dropped.take_if(|dropped| dropped == tag);
        self.problem = None;
        self.candidate = Some(Candidate {
            tag: tag.clone(),
            sha256,
            grants,
            approved: false,
        });
        Ok(Staged::New)
    }

    /// Notes that nothing could be staged from `source`. The live release and the candidate stay.
    pub fn failed(&mut self, source: &Source, problem: Problem) {
        if *source == self.source {
            self.problem = Some(problem);
        }
    }

    /// An operator approves the candidate with all that it asks for. Both values are those that the operator has seen, so
    /// that no other one gets the approval.
    pub fn promote(&mut self, tag: &str, sha256: &str) -> Result<(), Refusal> {
        let candidate = self.candidate.as_mut();
        let candidate = candidate.filter(|it| it.tag == tag && it.sha256 == sha256);
        candidate.ok_or(Refusal::NoCandidate)?.approved = true;
        Ok(())
    }

    /// The candidate as it is kept, also while it is held. Only the one from [`Self::ready`] may be deployed.
    pub fn candidate(&self) -> Option<&Candidate> {
        self.candidate.as_ref()
    }

    /// What the candidate asks for and the live version does not have. Empty without a candidate.
    pub fn needed_grants(&self) -> Grants {
        let candidate = self.candidate.as_ref();
        candidate.map_or_else(Grants::default, |it| it.grants.beyond(&self.grants))
    }

    /// The candidate, if it is to be deployed now. Each change of the feed can make it so.
    pub fn ready(&self) -> Option<&Candidate> {
        let candidate = self.candidate.as_ref()?;
        (candidate.approved || self.holds(candidate).is_empty()).then_some(candidate)
    }

    /// The release from [`Self::ready`] is live.
    pub fn activated(&mut self, tag: &str) -> Result<(), Refusal> {
        self.check_ready(tag)?;
        self.mark_tried(tag);
        let candidate = self.candidate.take().ok_or(Refusal::NoCandidate)?;
        self.live = Some(candidate.tag);
        self.grants = candidate.grants;
        // Without an approval, both were so before.
        self.trusted = true;
        self.paused = false;
        self.problem = None;
        Ok(())
    }

    /// The release from [`Self::ready`] does not run. It waits for an operator from now on. Not for a failure of the server,
    /// after which the same release can be tried again.
    pub fn did_not_start(&mut self, tag: &str) -> Result<(), Refusal> {
        self.check_ready(tag)?;
        self.mark_tried(tag);
        self.withdraw_approval();
        self.problem = Some(Problem::DidNotStart);
        Ok(())
    }

    /// An operator has made another version live, with these grants. `release` is the tag of the one that it came from, if that
    /// is from this source, with the digest of its archive, which older versions do not have. Without the digest, the release
    /// is only found if it is still known here. Nothing is automatic until [`Self::resume`] or the next promotion.
    ///
    /// Fails, and changes nothing, if the tag has come with another content since.
    pub fn rolled_back(
        &mut self,
        release: Option<(&str, Option<&str>)>,
        grants: Grants,
    ) -> Result<(), Refusal> {
        if let Some((tag, Some(sha256))) = release {
            self.restore(tag, sha256)?;
        }
        let release = release.and_then(|(tag, _)| self.seen(tag));
        self.live = release
            .filter(|seen| seen.tried)
            .map(|seen| seen.tag.clone());
        self.grants = grants;
        self.paused = true;
        self.withdraw_approval();
        // One that waited to come back is there now.
        let live = self.live.as_ref();
        self.candidate.take_if(|it| Some(&it.tag) == live);
        Ok(())
    }

    /// After [`Self::change_source`]: the live version came from this release of the source that is selected now. Its tag and
    /// digest are those that were stored with the version. This is no approval of the source, and a pause stays.
    ///
    /// Fails, and changes nothing, if the tag has come with another content since.
    pub fn restore_live(&mut self, tag: &str, sha256: &str) -> Result<(), Refusal> {
        self.restore(tag, sha256)?;
        self.live = Some(tag.to_owned());
        self.candidate.take_if(|candidate| candidate.tag == tag);
        Ok(())
    }

    /// For an app that was live before it got this feed: these are the grants of that version. Releases that ask for no more
    /// than these are not held for [`Hold::MoreGrants`].
    pub fn set_baseline(&mut self, grants: Grants) {
        self.grants = grants;
    }

    /// The digest of the archive that came with this tag, if it is still known.
    pub fn digest(&self, tag: &str) -> Option<&str> {
        self.seen(tag).map(|seen| seen.sha256.as_str())
    }

    pub fn resume(&mut self) {
        self.paused = false;
    }

    pub fn set_automatic(&mut self, automatic: bool) {
        self.automatic = automatic;
    }

    /// `None` follows the latest release. A candidate that is another release goes, with its archive. If it was not tried, it
    /// can come back once nothing is pinned. Of several such, only the one that came last can.
    pub fn pin(&mut self, tag: Option<&str>) -> Result<(), Refusal> {
        if tag.is_some_and(|tag| !github::is_tag(tag)) {
            return Err(Refusal::BadTag);
        }
        self.pinned = tag.map(str::to_owned);
        if let Some(tag) = tag {
            let place = |tag: &str| self.seen.iter().position(|seen| seen.tag == tag);
            let dropped = self
                .untried_candidate()
                .map(|candidate| candidate.tag.as_str())
                .filter(|it| *it != tag && place(it) > self.dropped.as_deref().and_then(place))
                .map(str::to_owned);
            self.dropped = dropped.or_else(|| self.dropped.take());
            self.candidate.take_if(|candidate| candidate.tag != tag);
            if self.candidate.is_none() {
                // It was about the candidate. Other problems are about a sync, and stay until one works.
                self.problem.take_if(|it| *it == Problem::DidNotStart);
            }
        }
        Ok(())
    }

    /// The live version stays, but the candidate goes with its archive, as do the pin and what was seen: tags mean something
    /// else there. If the live version is from that source, [`Self::restore_live`] has to follow.
    pub fn change_source(&mut self, source: Source) {
        if source == self.source {
            return;
        }
        *self = Self {
            paused: self.paused,
            grants: std::mem::take(&mut self.grants),
            ..Self::new(source, self.automatic)
        };
    }

    /// For operators. All texts are of characters that are checked.
    pub fn summary(&self) -> Value {
        let candidate = self.candidate.as_ref().map(|candidate| {
            let holds = self.holds(candidate).into_iter().map(Hold::code);
            json!({
                "tag": candidate.tag,
                "sha256": candidate.sha256,
                "approved": candidate.approved,
                "requested_grants": candidate.grants.0,
                "new_grants": candidate.grants.beyond(&self.grants).0,
                "held_for": holds.collect::<Vec<_>>(),
            })
        });
        json!({
            "repository": self.source.repository(),
            "asset": self.source.asset(),
            "pinned": self.pinned,
            "automatic": self.automatic,
            "paused": self.paused,
            "live": self.live,
            "candidate": candidate,
            "problem": self.problem.map(Problem::code),
        })
    }

    /// What [`Self::from_json`] reads. The archive of the candidate is not in it.
    pub fn to_json(&self) -> Value {
        let candidate = self.candidate.as_ref().map(|candidate| {
            json!({
                "tag": candidate.tag,
                "sha256": candidate.sha256,
                "grants": candidate.grants.0,
                "approved": candidate.approved,
            })
        });
        let seen = self
            .seen
            .iter()
            .map(|seen| json!({ "tag": seen.tag, "sha256": seen.sha256, "tried": seen.tried }));
        json!({
            "format": FORMAT,
            "repository": self.source.repository(),
            "asset": self.source.asset(),
            "pinned": self.pinned,
            "automatic": self.automatic,
            "trusted": self.trusted,
            "paused": self.paused,
            "live": self.live,
            "grants": self.grants.0,
            "candidate": candidate,
            "seen": seen.collect::<Vec<_>>(),
            "dropped": self.dropped,
            "problem": self.problem.map(Problem::code),
        })
    }

    /// `archive` is the one that is kept for the candidate, and there is one exactly if there is a candidate.
    pub fn from_json(value: &Value, archive: Option<&[u8]>) -> Result<Self, String> {
        let wrong = |what: &str| format!("the stored feed has a wrong `{what}`");
        if value["format"] != FORMAT {
            return Err(wrong("format"));
        }
        let mut feed = Self::new(
            Source::new(text(value, "repository")?, text(value, "asset")?)?,
            flag(value, "automatic")?,
        );
        feed.trusted = flag(value, "trusted")?;
        feed.paused = flag(value, "paused")?;
        feed.grants = grants(value)?;
        let seen = value["seen"].as_array().ok_or_else(|| wrong("seen"))?;
        if seen.len() > MOST_SEEN {
            return Err(wrong("seen"));
        }
        for entry in seen {
            let entry = Seen {
                tag: text(entry, "tag")?.to_owned(),
                sha256: text(entry, "sha256")?.to_owned(),
                tried: flag(entry, "tried")?,
            };
            let is_release = github::is_tag(&entry.tag) && is_sha256(&entry.sha256);
            if !is_release || feed.seen(&entry.tag).is_some() {
                return Err(wrong("seen"));
            }
            feed.seen.push(entry);
        }
        // Feeds from before this was kept do not have it.
        if !value["dropped"].is_null() {
            let dropped = feed.seen(text(value, "dropped")?);
            let dropped = dropped.filter(|seen| !seen.tried);
            feed.dropped = Some(dropped.ok_or_else(|| wrong("dropped"))?.tag.clone());
        }
        if !value["pinned"].is_null() {
            let pinned = feed.pin(Some(text(value, "pinned")?));
            pinned.map_err(|_| wrong("pinned"))?;
        }
        if !value["live"].is_null() {
            let live = feed.seen(text(value, "live")?).filter(|seen| seen.tried);
            feed.live = Some(live.ok_or_else(|| wrong("live"))?.tag.clone());
        }
        if !value["problem"].is_null() {
            let code = text(value, "problem")?;
            let problem = Problem::ALL.into_iter().find(|it| it.code() == code);
            feed.problem = Some(problem.ok_or_else(|| wrong("problem"))?);
        }
        let candidate = &value["candidate"];
        if candidate.is_null() != archive.is_none() {
            return Err(wrong("candidate"));
        }
        if let Some(archive) = archive {
            let candidate = Candidate {
                tag: text(candidate, "tag")?.to_owned(),
                sha256: text(candidate, "sha256")?.to_owned(),
                grants: grants(candidate)?,
                approved: flag(candidate, "approved")?,
            };
            let tag = Some(&candidate.tag);
            let is_seen = feed
                .seen(&candidate.tag)
                .is_some_and(|seen| seen.sha256 == candidate.sha256);
            let is_wanted = feed.pinned.is_none() || feed.pinned.as_ref() == tag;
            if !is_seen
                || !is_wanted
                || feed.live.as_ref() == tag
                || feed.dropped.as_ref() == tag
                || archive.len() as u64 > github::LARGEST_ARCHIVE
                || github::hash(archive) != candidate.sha256
            {
                return Err(wrong("candidate"));
            }
            feed.candidate = Some(candidate);
        }
        Ok(feed)
    }

    /// Why this candidate needs an approval, whether it has one or not.
    fn holds(&self, candidate: &Candidate) -> Vec<Hold> {
        let has_more = !candidate.grants.0.is_subset(&self.grants.0);
        let was_tried = self.seen(&candidate.tag).is_some_and(|seen| seen.tried);
        // It would be a downgrade, which only a pin asks for.
        let is_older = self.pinned.is_none() && !self.is_newest(&candidate.tag);
        let holds = [
            (!self.trusted, Hold::NewSource),
            (!self.automatic || is_older, Hold::Manual),
            (self.paused, Hold::RolledBack),
            (has_more, Hold::MoreGrants),
            (was_tried, Hold::TriedBefore),
        ];
        let holds = holds.into_iter().filter(|(applies, _)| *applies);
        holds.map(|(_, hold)| hold).collect()
    }

    fn check_ready(&self, tag: &str) -> Result<(), Refusal> {
        let ready = self.ready().filter(|candidate| candidate.tag == tag);
        ready.map(drop).ok_or(Refusal::NoCandidate)
    }

    fn withdraw_approval(&mut self) {
        if let Some(candidate) = &mut self.candidate {
            candidate.approved = false;
        }
    }

    fn seen(&self, tag: &str) -> Option<&Seen> {
        self.seen.iter().find(|seen| seen.tag == tag)
    }

    fn is_newest(&self, tag: &str) -> bool {
        self.seen.last().is_some_and(|last| last.tag == tag)
    }

    fn untried_candidate(&self) -> Option<&Candidate> {
        let candidate = self.candidate.as_ref()?;
        let seen = self.seen(&candidate.tag)?;
        (!seen.tried).then_some(candidate)
    }

    fn mark_tried(&mut self, tag: &str) {
        for seen in self.seen.iter_mut().filter(|seen| seen.tag == tag) {
            seen.tried = true;
        }
    }

    /// The caller replaces the candidate, so that only the live release and the dropped one must not be forgotten.
    fn remember(&mut self, tag: &str, sha256: &str) {
        if self.seen.len() >= MOST_SEEN {
            let kept = [self.live.as_ref(), self.dropped.as_ref()];
            let mut seen = self.seen.iter();
            let oldest = seen.position(|seen| !kept.contains(&Some(&seen.tag)));
            if let Some(oldest) = oldest {
                self.seen.remove(oldest);
            }
        }
        self.seen.push(Seen {
            tag: tag.to_owned(),
            sha256: sha256.to_owned(),
            tried: false,
        });
    }

    /// Notes that a release was live, even if it is not known here any more. Fails if its tag has another content here.
    fn restore(&mut self, tag: &str, sha256: &str) -> Result<(), Refusal> {
        if let Some(seen) = self.seen.iter_mut().find(|seen| seen.tag == tag) {
            if seen.sha256 != sha256 {
                return Err(Refusal::TagReplaced);
            }
            seen.tried = true;
            self.dropped.take_if(|dropped| dropped == tag);
            return Ok(());
        }
        if self.seen.len() >= MOST_SEEN {
            let waiting = self.candidate.as_ref().map(|candidate| &candidate.tag);
            let kept = [waiting, self.dropped.as_ref()];
            let mut seen = self.seen.iter();
            let oldest = seen.position(|seen| !kept.contains(&Some(&seen.tag)));
            if let Some(oldest) = oldest {
                self.seen.remove(oldest);
            }
        }
        // It came before all that is known here.
        let seen = Seen {
            tag: tag.to_owned(),
            sha256: sha256.to_owned(),
            tried: true,
        };
        self.seen.insert(0, seen);
        Ok(())
    }
}

/// Whether `text` is such as [`github::hash`] gives.
pub fn is_sha256(text: &str) -> bool {
    let is_digit = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    text.len() == 64 && text.bytes().all(is_digit)
}

fn text<'a>(value: &'a Value, name: &str) -> Result<&'a str, String> {
    value[name]
        .as_str()
        .ok_or_else(|| format!("the stored feed has no text `{name}`"))
}

fn flag(value: &Value, name: &str) -> Result<bool, String> {
    value[name]
        .as_bool()
        .ok_or_else(|| format!("the stored feed has no `{name}` that is true or false"))
}

fn grants(value: &Value) -> Result<Grants, String> {
    let wrong = || "the stored feed has wrong `grants`".to_owned();
    let names = value["grants"].as_array().ok_or_else(wrong)?;
    let names = names.iter().map(|name| name.as_str().ok_or_else(wrong));
    Grants::new(names.collect::<Result<Vec<_>, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HTTP: &str = "@neocloud/http";
    const SQL: &str = "@neocloud/sql";

    fn source() -> Source {
        Source::new("flying-dice/shop", "shop.tar.gz").unwrap()
    }

    fn release(tag: &str) -> Release {
        Release {
            tag: tag.to_owned(),
            archive: format!("archive of {tag}").into_bytes(),
        }
    }

    fn of(names: &[&str]) -> Grants {
        Grants::new(names).unwrap()
    }

    fn stage(feed: &mut Feed, tag: &str) -> Result<Staged, Refusal> {
        feed.stage(&source(), &release(tag), of(&[HTTP]))
    }

    fn promote(feed: &mut Feed, tag: &str) {
        let sha256 = github::hash(&release(tag).archive);
        feed.promote(tag, &sha256).unwrap();
        feed.activated(tag).unwrap();
    }

    /// With `v1` live, and automatic.
    fn installed() -> Feed {
        let mut feed = Feed::new(source(), true);
        assert_eq!(stage(&mut feed, "v1"), Ok(Staged::New));
        promote(&mut feed, "v1");
        feed
    }

    fn ready(feed: &Feed) -> Option<&str> {
        feed.ready().map(|candidate| candidate.tag.as_str())
    }

    fn held_for(feed: &Feed) -> Value {
        feed.summary()["candidate"]["held_for"].clone()
    }

    #[test]
    fn the_first_release_waits_for_an_operator() {
        let mut feed = Feed::new(source(), true);
        assert_eq!(feed.wanted(), (&source(), None));
        stage(&mut feed, "v1").unwrap();
        assert_eq!(ready(&feed), None);
        assert_eq!(held_for(&feed), json!(["new_source", "more_grants"]));
        assert_eq!(feed.activated("v1"), Err(Refusal::NoCandidate));
        promote(&mut feed, "v1");
        assert_eq!(feed.summary()["live"], "v1");
        assert_eq!(feed.summary()["candidate"], Value::Null);
    }

    #[test]
    fn a_new_release_is_deployed_once() {
        let mut feed = installed();
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::New));
        assert_eq!(ready(&feed), Some("v2"));
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::Repeated));
        feed.activated("v2").unwrap();
        for tag in ["v2", "v1"] {
            assert_eq!(stage(&mut feed, tag), Ok(Staged::Repeated));
            assert_eq!(ready(&feed), None);
        }
        assert_eq!(feed.activated("v2"), Err(Refusal::NoCandidate));
    }

    #[test]
    fn manual_updates_wait() {
        let mut feed = installed();
        feed.set_automatic(false);
        stage(&mut feed, "v2").unwrap();
        assert_eq!(ready(&feed), None);
        assert_eq!(held_for(&feed), json!(["manual"]));
        feed.set_automatic(true);
        assert_eq!(ready(&feed), Some("v2"));
    }

    #[test]
    fn more_grants_wait_and_fewer_do_not() {
        let mut feed = installed();
        let more = of(&[HTTP, SQL]);
        feed.stage(&source(), &release("v2"), more.clone()).unwrap();
        assert_eq!(ready(&feed), None);
        assert_eq!(held_for(&feed), json!(["more_grants"]));
        let summary = feed.summary();
        assert_eq!(summary["candidate"]["requested_grants"], json!([HTTP, SQL]));
        assert_eq!(summary["candidate"]["new_grants"], json!([SQL]));
        assert_eq!(summary["live"], "v1");
        // It can be inspected while it is held.
        let candidate = feed.candidate().unwrap();
        assert_eq!(candidate.tag, "v2");
        assert_eq!(candidate.sha256, github::hash(&release("v2").archive));
        assert!(candidate.grants().names().eq([HTTP, SQL]));
        assert_eq!(feed.needed_grants(), of(&[SQL]));
        promote(&mut feed, "v2");
        assert_eq!(feed.candidate(), None);
        assert_eq!(feed.needed_grants(), Grants::default());

        stage(&mut feed, "v3").unwrap();
        assert_eq!(ready(&feed), Some("v3"));
        feed.activated("v3").unwrap();
        // What was given up needs an approval again.
        feed.stage(&source(), &release("v4"), more).unwrap();
        assert_eq!(held_for(&feed), json!(["more_grants"]));
        feed.stage(&source(), &release("v5"), of(&[LUTE])).unwrap();
        assert_eq!(held_for(&feed), json!(["more_grants"]));
    }

    #[test]
    fn grants_are_known() {
        assert!(Grants::new([HTTP, manifest::REGISTRY, "legacy"]).is_ok());
        for name in ["", "@neocloud/cron", "@lute/*", "<b>"] {
            assert!(Grants::new([name]).is_err(), "{name}");
        }
    }

    #[test]
    fn an_approval_is_for_one_content() {
        let mut feed = installed();
        feed.set_automatic(false);
        stage(&mut feed, "v2").unwrap();
        let sha256 = github::hash(&release("v2").archive);
        assert_eq!(feed.promote("v2", "other"), Err(Refusal::NoCandidate));
        assert_eq!(feed.promote("v3", &sha256), Err(Refusal::NoCandidate));
        feed.promote("v2", &sha256).unwrap();
        assert_eq!(ready(&feed), Some("v2"));
        stage(&mut feed, "v3").unwrap();
        assert_eq!(ready(&feed), None);
    }

    #[test]
    fn a_failed_sync_changes_only_the_problem() {
        let mut feed = installed();
        feed.set_automatic(false);
        stage(&mut feed, "v2").unwrap();
        let before = feed.clone();
        for problem in [Problem::SyncFailed, Problem::BadArchive] {
            feed.failed(&source(), problem);
            assert_eq!(feed.summary()["problem"], problem.code());
        }
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::Repeated));
        assert_eq!(feed, before);
        // One that began before the source was changed.
        let other = Source::new("flying-dice/other", "shop.tar.gz").unwrap();
        feed.failed(&other, Problem::SyncFailed);
        assert_eq!(feed, before);
    }

    #[test]
    fn a_release_that_does_not_start_is_not_tried_again_by_itself() {
        let mut feed = installed();
        stage(&mut feed, "v2").unwrap();
        feed.did_not_start("v2").unwrap();
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::Repeated));
        assert_eq!(ready(&feed), None);
        assert_eq!(held_for(&feed), json!(["tried_before"]));
        assert_eq!(feed.summary()["problem"], "did_not_start");
        assert_eq!(feed.summary()["live"], "v1");
        stage(&mut feed, "v3").unwrap();
        assert_eq!(ready(&feed), Some("v3"));
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::Repeated));
        assert_eq!(ready(&feed), Some("v3"));
    }

    #[test]
    fn a_rollback_pauses_updates() {
        let mut feed = installed();
        stage(&mut feed, "v2").unwrap();
        feed.activated("v2").unwrap();
        // As for a version from before digests were kept.
        feed.rolled_back(Some(("v1", None)), of(&[HTTP])).unwrap();
        assert_eq!(feed.summary()["live"], "v1");
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::Repeated));
        assert_eq!(ready(&feed), None);
        stage(&mut feed, "v3").unwrap();
        assert_eq!(held_for(&feed), json!(["rolled_back"]));
        let mut resumed = feed.clone();
        resumed.resume();
        assert_eq!(ready(&resumed), Some("v3"));
        promote(&mut feed, "v3");
        assert_eq!(feed.summary()["paused"], false);
    }

    #[test]
    fn a_rollback_takes_an_approval_back() {
        let mut feed = installed();
        stage(&mut feed, "v2").unwrap();
        let sha256 = github::hash(&release("v2").archive);
        feed.promote("v2", &sha256).unwrap();
        // A version that was not deployed from the feed.
        feed.rolled_back(None, Grants::default()).unwrap();
        assert_eq!(ready(&feed), None);
        assert_eq!(held_for(&feed), json!(["rolled_back", "more_grants"]));
        assert_eq!(feed.summary()["live"], Value::Null);
    }

    #[test]
    fn a_tag_keeps_its_content() {
        let mut feed = installed();
        stage(&mut feed, "v2").unwrap();
        for tag in ["v1", "v2"] {
            let other = Release {
                archive: b"other".to_vec(),
                ..release(tag)
            };
            let staged = feed.stage(&source(), &other, of(&[HTTP]));
            assert_eq!(staged, Err(Refusal::TagReplaced));
            assert_eq!(feed.summary()["problem"], "tag_replaced");
            assert_eq!(ready(&feed), Some("v2"));
        }
    }

    #[test]
    fn a_pin_takes_only_its_release() {
        let mut feed = installed();
        stage(&mut feed, "v2").unwrap();
        assert_eq!(feed.pin(Some("../v3")), Err(Refusal::BadTag));
        feed.pin(Some("v3")).unwrap();
        assert_eq!(feed.wanted(), (&source(), Some("v3")));
        assert_eq!(ready(&feed), None);
        assert_eq!(stage(&mut feed, "v2"), Err(Refusal::OtherTag));
        stage(&mut feed, "v3").unwrap();
        feed.activated("v3").unwrap();
        assert_eq!(feed.summary()["live"], "v3");
    }

    /// `v2` waited until a pin dropped it for `hotfix`, which came later and is live. Nothing is pinned any more.
    fn hotfixed() -> Feed {
        let mut feed = installed();
        stage(&mut feed, "v2").unwrap();
        feed.pin(Some("hotfix")).unwrap();
        stage(&mut feed, "hotfix").unwrap();
        feed.activated("hotfix").unwrap();
        feed.pin(None).unwrap();
        feed
    }

    #[test]
    fn a_dropped_release_comes_back_after_a_hotfix_with_an_approval() {
        let feed = hotfixed();
        let mut feed = Feed::from_json(&feed.to_json(), None).unwrap();
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::New));
        assert_eq!(ready(&feed), None);
        assert_eq!(held_for(&feed), json!(["manual"]));
        assert_eq!(feed.dropped, None);
        // The hold outlasts a restart too.
        let archive = release("v2").archive;
        let read = Feed::from_json(&feed.to_json(), Some(&archive)).unwrap();
        assert_eq!(held_for(&read), json!(["manual"]));

        promote(&mut feed, "v2");
        for tag in ["v1", "v2", "hotfix"] {
            assert_eq!(stage(&mut feed, tag), Ok(Staged::Repeated), "{tag}");
        }
        stage(&mut feed, "v3").unwrap();
        assert_eq!(ready(&feed), Some("v3"));
    }

    #[test]
    fn a_dropped_release_comes_back_by_itself_if_none_came_since() {
        let mut feed = installed();
        stage(&mut feed, "v2").unwrap();
        feed.pin(Some("v1")).unwrap();
        assert_eq!(stage(&mut feed, "v1"), Ok(Staged::Repeated));
        feed.pin(None).unwrap();
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::New));
        assert_eq!(ready(&feed), Some("v2"));
    }

    #[test]
    fn a_dropped_release_waits_for_the_pinned_one_to_be_tried() {
        let mut feed = installed();
        stage(&mut feed, "v2").unwrap();
        feed.pin(Some("hotfix")).unwrap();
        stage(&mut feed, "hotfix").unwrap();
        feed.pin(None).unwrap();
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::Repeated));
        assert_eq!(feed.candidate().unwrap().tag, "hotfix");
        feed.did_not_start("hotfix").unwrap();
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::New));
        assert_eq!(held_for(&feed), json!(["manual"]));
    }

    #[test]
    fn a_dropped_release_is_over_once_a_newer_one_comes() {
        let mut feed = hotfixed();
        stage(&mut feed, "v3").unwrap();
        assert_eq!(feed.dropped, None);
        feed.activated("v3").unwrap();
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::Repeated));

        let mut feed = hotfixed();
        let other = Source::new("flying-dice/other", "shop.tar.gz").unwrap();
        feed.change_source(other);
        assert_eq!(feed.dropped, None);
    }

    #[test]
    fn a_dropped_release_is_not_forgotten() {
        let mut feed = installed();
        stage(&mut feed, "v2").unwrap();
        for number in 3..MOST_SEEN + 5 {
            let tag = format!("v{number}");
            feed.pin(Some(&tag)).unwrap();
            stage(&mut feed, &tag).unwrap();
            feed.activated(&tag).unwrap();
        }
        assert_eq!(feed.seen.len(), MOST_SEEN);
        feed.pin(None).unwrap();
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::New));
        assert_eq!(held_for(&feed), json!(["manual"]));
    }

    #[test]
    fn a_feed_from_before_dropped_releases_were_kept_is_read() {
        let feed = installed();
        let mut stored = feed.to_json();
        stored.as_object_mut().unwrap().remove("dropped").unwrap();
        assert_eq!(Feed::from_json(&stored, None), Ok(feed));
    }

    #[test]
    fn a_pin_can_bring_a_release_back_with_an_approval() {
        let mut feed = installed();
        stage(&mut feed, "v2").unwrap();
        feed.activated("v2").unwrap();
        feed.pin(Some("v1")).unwrap();
        assert_eq!(stage(&mut feed, "v1"), Ok(Staged::New));
        assert_eq!(ready(&feed), None);
        assert_eq!(held_for(&feed), json!(["tried_before"]));
        let mut rolled_back = feed.clone();
        let release = Some(("v1", None));
        rolled_back.rolled_back(release, of(&[HTTP])).unwrap();
        assert_eq!(rolled_back.summary()["candidate"], Value::Null);
        promote(&mut feed, "v1");
        assert_eq!(feed.summary()["live"], "v1");
    }

    #[test]
    fn a_superseded_release_does_not_come_back_by_itself() {
        let mut feed = Feed::new(source(), true);
        stage(&mut feed, "v1").unwrap();
        stage(&mut feed, "v2").unwrap();
        // While the newer one waits, and once it is live.
        let waiting = feed.clone();
        assert_eq!(stage(&mut feed, "v1"), Ok(Staged::Repeated));
        assert_eq!(feed, waiting);
        promote(&mut feed, "v2");
        let live = feed.clone();
        assert_eq!(stage(&mut feed, "v1"), Ok(Staged::Repeated));
        assert_eq!(feed, live);
        let mut read = Feed::from_json(&feed.to_json(), None).unwrap();
        assert_eq!(stage(&mut read, "v1"), Ok(Staged::Repeated));

        // An operator can still want it.
        feed.pin(Some("v1")).unwrap();
        assert_eq!(stage(&mut feed, "v1"), Ok(Staged::New));
        assert_eq!(feed.candidate().unwrap().tag, "v1");
    }

    #[test]
    fn a_release_that_a_pin_has_dropped_comes_back_until_a_newer_one_comes() {
        let mut feed = installed();
        feed.set_automatic(false);
        stage(&mut feed, "v2").unwrap();
        feed.pin(Some("v1")).unwrap();
        assert_eq!(feed.candidate(), None);
        feed.pin(None).unwrap();
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::New));

        // The newer one came while it was pinned, and still waits.
        feed.pin(Some("v3")).unwrap();
        stage(&mut feed, "v3").unwrap();
        feed.pin(None).unwrap();
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::Repeated));
        assert_eq!(feed.candidate().unwrap().tag, "v3");
        // Once a pin has dropped that too, only the newest one comes back.
        feed.pin(Some("v1")).unwrap();
        feed.pin(None).unwrap();
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::Repeated));
        assert_eq!(feed.candidate(), None);
        assert_eq!(stage(&mut feed, "v3"), Ok(Staged::New));
    }

    #[test]
    fn the_newest_release_waits_for_an_older_pinned_one_once_a_pin_has_dropped_it() {
        let mut feed = installed();
        feed.set_automatic(false);
        stage(&mut feed, "v2").unwrap();
        stage(&mut feed, "v3").unwrap();
        feed.pin(Some("v2")).unwrap();
        assert_eq!(stage(&mut feed, "v2"), Ok(Staged::New));
        feed.pin(None).unwrap();
        let archive = release("v2").archive;
        let mut feed = Feed::from_json(&feed.to_json(), Some(&archive)).unwrap();
        assert_eq!(stage(&mut feed, "v3"), Ok(Staged::Repeated));
        assert_eq!(feed.candidate().unwrap().tag, "v2");

        // One that was never seen still takes its place, and the dropped one is over.
        let mut newer = feed.clone();
        assert_eq!(stage(&mut newer, "v4"), Ok(Staged::New));
        assert_eq!(newer.candidate().unwrap().tag, "v4");
        assert_eq!(stage(&mut newer, "v3"), Ok(Staged::Repeated));
        assert_eq!(newer.candidate().unwrap().tag, "v4");

        promote(&mut feed, "v2");
        assert_eq!(stage(&mut feed, "v3"), Ok(Staged::New));
        assert_eq!(feed.candidate().unwrap().tag, "v3");
    }

    #[test]
    fn releases_from_ci_follow_each_other_without_a_pin() {
        let mut feed = installed();
        feed.set_automatic(false);
        for tag in ["v2", "v3"] {
            assert_eq!(stage(&mut feed, tag), Ok(Staged::New));
        }
        // Jobs that run again.
        for tag in ["v1", "v2", "v3"] {
            assert_eq!(stage(&mut feed, tag), Ok(Staged::Repeated), "{tag}");
            assert_eq!(feed.candidate().unwrap().tag, "v3");
        }
        promote(&mut feed, "v3");
        feed.set_automatic(true);
        assert_eq!(stage(&mut feed, "v4"), Ok(Staged::New));
        assert_eq!(ready(&feed), Some("v4"));
        feed.activated("v4").unwrap();
        assert_eq!(feed.summary()["live"], "v4");
        assert_eq!(feed.summary()["problem"], Value::Null);
    }

    /// `v1` is live, and `v2` did not start and waits.
    fn not_started() -> Feed {
        let mut feed = installed();
        stage(&mut feed, "v2").unwrap();
        feed.did_not_start("v2").unwrap();
        feed
    }

    #[test]
    fn a_pin_takes_the_failure_of_the_candidate_that_it_drops() {
        let mut feed = not_started();
        feed.pin(Some("v1")).unwrap();
        assert_eq!(feed.candidate(), None);
        assert_eq!(feed.problem, None);
        assert_eq!(stage(&mut feed, "v1"), Ok(Staged::Repeated));
        assert_eq!(feed.problem, None);
    }

    #[test]
    fn a_failure_stays_while_its_candidate_waits() {
        let mut feed = not_started();
        // `v1` is live.
        for tag in ["v1", "v2"] {
            assert_eq!(stage(&mut feed, tag), Ok(Staged::Repeated));
            assert_eq!(feed.problem, Some(Problem::DidNotStart), "{tag}");
        }
        for pinned in [Some("v2"), None] {
            feed.pin(pinned).unwrap();
            assert_eq!(stage(&mut feed, "v2"), Ok(Staged::Repeated));
            assert_eq!(feed.problem, Some(Problem::DidNotStart), "{pinned:?}");
        }
    }

    #[test]
    fn a_pin_keeps_the_problem_of_a_sync() {
        for problem in [
            Problem::SyncFailed,
            Problem::BadArchive,
            Problem::TagReplaced,
        ] {
            let mut feed = not_started();
            feed.failed(&source(), problem);
            feed.pin(Some("v1")).unwrap();
            assert_eq!(feed.candidate(), None);
            assert_eq!(feed.problem, Some(problem));
            stage(&mut feed, "v1").unwrap();
            assert_eq!(feed.problem, None);
        }
    }

    #[test]
    fn a_stored_failure_without_its_candidate_goes_with_the_next_sync() {
        let mut feed = not_started();
        feed.pin(Some("v1")).unwrap();
        let mut stored = feed.to_json();
        // As it was kept before a pin took it.
        stored["problem"] = json!("did_not_start");
        let mut feed = Feed::from_json(&stored, None).unwrap();
        assert_eq!(feed.problem, Some(Problem::DidNotStart));
        assert_eq!(stage(&mut feed, "v1"), Ok(Staged::Repeated));
        assert_eq!(feed.problem, None);
    }

    /// With `v1` live before the source was another one for a while.
    fn returned() -> Feed {
        let mut feed = installed();
        let other = Source::new("flying-dice/other", "shop.tar.gz").unwrap();
        feed.change_source(other);
        feed.change_source(source());
        assert_eq!(feed.digest("v1"), None);
        feed
    }

    #[test]
    fn the_live_release_is_restored_without_an_approval_of_its_source() {
        let sha256 = github::hash(&release("v1").archive);
        for is_paused in [false, true] {
            let mut feed = returned();
            feed.paused = is_paused;
            feed.restore_live("v1", &sha256).unwrap();
            assert_eq!(feed.summary()["live"], "v1");
            assert_eq!(feed.summary()["paused"], is_paused);
            assert_eq!(stage(&mut feed, "v1"), Ok(Staged::Repeated));
            assert_eq!(feed.candidate(), None);
            assert_eq!(Feed::from_json(&feed.to_json(), None), Ok(feed.clone()));

            stage(&mut feed, "v2").unwrap();
            assert_eq!(ready(&feed), None);
            assert_eq!(held_for(&feed)[0], "new_source");
        }
    }

    #[test]
    fn a_live_release_with_another_content_is_not_restored() {
        let mut feed = returned();
        stage(&mut feed, "v1").unwrap();
        let before = feed.clone();
        let restored = feed.restore_live("v1", &github::hash(b"other"));
        assert_eq!(restored, Err(Refusal::TagReplaced));
        assert_eq!(feed, before);
    }

    #[test]
    fn a_rollback_restores_a_release_that_was_forgotten() {
        let sha256 = github::hash(&release("v1").archive);
        let mut feed = returned();
        stage(&mut feed, "v2").unwrap();
        let mut without = feed.clone();
        let kept = Some(("v1", Some(sha256.as_str())));
        feed.rolled_back(kept, of(&[HTTP])).unwrap();
        assert_eq!(feed.summary()["live"], "v1");
        assert_eq!(feed.digest("v1"), Some(sha256.as_str()));
        assert_eq!(feed.candidate().unwrap().tag, "v2");
        assert_eq!(stage(&mut feed, "v1"), Ok(Staged::Repeated));
        let archive = release("v2").archive;
        assert_eq!(Feed::from_json(&feed.to_json(), Some(&archive)), Ok(feed));

        // A version from before digests were kept.
        without
            .rolled_back(Some(("v1", None)), of(&[HTTP]))
            .unwrap();
        assert_eq!(without.summary()["live"], Value::Null);
    }

    #[test]
    fn a_rollback_takes_the_same_release_that_waits() {
        let sha256 = github::hash(&release("v1").archive);
        let mut feed = returned();
        stage(&mut feed, "v1").unwrap();
        let kept = Some(("v1", Some(sha256.as_str())));
        feed.rolled_back(kept, of(&[HTTP])).unwrap();
        assert_eq!(feed.summary()["live"], "v1");
        assert_eq!(feed.candidate(), None);
        assert_eq!(stage(&mut feed, "v1"), Ok(Staged::Repeated));
        assert_eq!(Feed::from_json(&feed.to_json(), None), Ok(feed));
    }

    #[test]
    fn a_rollback_to_a_tag_with_another_content_is_refused() {
        let mut feed = returned();
        stage(&mut feed, "v1").unwrap();
        let before = feed.clone();
        let other = github::hash(b"other");
        let kept = Some(("v1", Some(other.as_str())));
        let refused = feed.rolled_back(kept, Grants::default());
        assert_eq!(refused, Err(Refusal::TagReplaced));
        assert_eq!(feed, before);
    }

    #[test]
    fn a_restored_release_keeps_the_limit_and_the_candidate() {
        let mut feed = returned();
        for number in 2..MOST_SEEN + 2 {
            stage(&mut feed, &format!("v{number}")).unwrap();
        }
        // The oldest one waits.
        feed.pin(Some("v2")).unwrap();
        stage(&mut feed, "v2").unwrap();
        let sha256 = github::hash(&release("v1").archive);
        let kept = Some(("v1", Some(sha256.as_str())));
        feed.rolled_back(kept, of(&[HTTP])).unwrap();
        assert_eq!(feed.seen.len(), MOST_SEEN);
        assert!(feed.seen("v2").is_some() && feed.seen("v3").is_none());
        let archive = release("v2").archive;
        assert_eq!(Feed::from_json(&feed.to_json(), Some(&archive)), Ok(feed));
    }

    #[test]
    fn a_baseline_is_what_the_live_version_has() {
        let mut feed = Feed::new(source(), true);
        feed.set_baseline(of(&[HTTP]));
        stage(&mut feed, "v1").unwrap();
        assert_eq!(held_for(&feed), json!(["new_source"]));
        assert_eq!(feed.needed_grants(), Grants::default());
        let more = of(&[HTTP, SQL]);
        feed.stage(&source(), &release("v2"), more).unwrap();
        assert_eq!(held_for(&feed), json!(["new_source", "more_grants"]));
        assert_eq!(feed.needed_grants(), of(&[SQL]));
    }

    #[test]
    fn another_source_starts_anew() {
        let mut feed = installed();
        feed.pin(Some("v2")).unwrap();
        stage(&mut feed, "v2").unwrap();
        let before = feed.clone();
        feed.change_source(source());
        assert_eq!(feed, before);

        let other = Source::new("flying-dice/other", "shop.tar.gz").unwrap();
        feed.change_source(other.clone());
        assert_eq!(feed.wanted(), (&other, None));
        assert_eq!(ready(&feed), None);
        assert_eq!(stage(&mut feed, "v2"), Err(Refusal::OtherSource));
        let staged = feed.stage(&other, &release("v1"), of(&[HTTP]));
        assert_eq!(staged, Ok(Staged::New));
        assert_eq!(held_for(&feed), json!(["new_source"]));
    }

    #[test]
    fn unusable_releases_are_refused() {
        let mut feed = installed();
        let before = feed.clone();
        assert_eq!(stage(&mut feed, "<b>"), Err(Refusal::BadTag));
        let large = Release {
            tag: "v2".to_owned(),
            archive: vec![0; github::LARGEST_ARCHIVE as usize + 1],
        };
        let staged = feed.stage(&source(), &large, of(&[HTTP]));
        assert_eq!(staged, Err(Refusal::TooLarge));
        assert_eq!(feed, before);
        assert!(Refusal::TooLarge.to_string().contains("too large"));
    }

    #[test]
    fn the_history_has_a_limit_and_keeps_the_live_release() {
        let mut feed = installed();
        feed.set_automatic(false);
        for number in 2..=MOST_SEEN + 2 {
            stage(&mut feed, &format!("v{number}")).unwrap();
        }
        assert_eq!(feed.seen.len(), MOST_SEEN);
        assert!(feed.seen("v1").is_some() && feed.seen("v2").is_none());
        let tag = format!("v{}", MOST_SEEN + 2);
        let archive = release(&tag).archive;
        assert_eq!(Feed::from_json(&feed.to_json(), Some(&archive)), Ok(feed));
    }

    #[test]
    fn a_feed_is_the_same_once_it_is_read() {
        let mut feed = installed();
        assert_eq!(Feed::from_json(&feed.to_json(), None), Ok(feed.clone()));
        feed.pin(Some("v2")).unwrap();
        stage(&mut feed, "v2").unwrap();
        let archive = release("v2").archive;
        let sha256 = github::hash(&archive);
        feed.promote("v2", &sha256).unwrap();
        for problem in Problem::ALL {
            feed.failed(&source(), problem);
            let text = feed.to_json().to_string();
            let read = Feed::from_json(&serde_json::from_str(&text).unwrap(), Some(&archive));
            assert_eq!(read.as_ref(), Ok(&feed));
        }
    }

    #[test]
    fn a_stored_feed_is_checked() {
        let mut feed = installed();
        stage(&mut feed, "v2").unwrap();
        let archive = release("v2").archive;
        let stored = feed.to_json();
        assert!(Feed::from_json(&stored, Some(&archive)).is_ok());
        assert!(Feed::from_json(&stored, None).is_err());
        assert!(Feed::from_json(&stored, Some(b"other")).is_err());
        assert!(Feed::from_json(&installed().to_json(), Some(&archive)).is_err());
        assert!(Feed::from_json(&Value::Null, None).is_err());
        let twice = json!([stored["seen"][0], stored["seen"][0], stored["seen"][1]]);
        for (path, value) in [
            ("/format", json!(2)),
            ("/repository", json!("https://example.com")),
            ("/asset", json!("../shop.tar.gz")),
            ("/automatic", json!("yes")),
            ("/trusted", Value::Null),
            ("/paused", json!(0)),
            ("/pinned", json!("v3")),
            ("/pinned", json!("a/b")),
            ("/live", json!("v3")),
            // It was never live.
            ("/live", json!("v2")),
            ("/grants", json!(["@neocloud/cron"])),
            ("/grants", json!([1])),
            ("/problem", json!("<b>")),
            ("/seen", json!([])),
            ("/seen", twice),
            ("/seen/0/tag", json!("a b")),
            ("/seen/0/sha256", json!("AB")),
            ("/seen/0/tried", Value::Null),
            ("/dropped", json!(1)),
            ("/dropped", json!("v3")),
            // It was live.
            ("/dropped", json!("v1")),
            // It waits.
            ("/dropped", json!("v2")),
            ("/candidate", Value::Null),
            ("/candidate/tag", json!("v1")),
            ("/candidate/sha256", json!("0".repeat(64))),
            ("/candidate/grants", Value::Null),
            ("/candidate/approved", Value::Null),
        ] {
            let mut changed = stored.clone();
            *changed.pointer_mut(path).unwrap() = value.clone();
            let read = Feed::from_json(&changed, Some(&archive));
            assert!(read.is_err(), "{path} {value}");
        }
    }
}
