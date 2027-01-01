//! What has happened to each app lately, for operators who read it through the API.
//!
//! Nothing that an app, a request or PostgreSQL says gets in here, because it can hold secrets: an entry has fixed texts, the version, and at most a file of
//! the app with a line. The whole text of an error is only on the output of the server. This is in memory, has a limit, and ends with the server.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

use crate::app::{App, Name, Version};

/// The ones that were used longest ago go first. It also counts names whose first deployment has failed.
const MOST_APPS: usize = 1024;
/// Of one app. They are apart from the reports, so that an app that fails all the time does not push out why its deployment has failed.
const MOST_CHANGES: usize = 50;
/// Of one app, for what it does while it runs.
const MOST_REPORTS: usize = 50;
/// Of one app, in all.
pub const MOST_ENTRIES: usize = MOST_CHANGES + MOST_REPORTS;
/// In bytes. A longer path is left out.
const LONGEST_PATH: usize = 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Deployed,
    RolledBack,
    /// With the server.
    Started,
    DeploymentFailed,
    RollbackFailed,
    StartFailed,
    /// The app has called `warn`.
    Warned,
    /// While it ran.
    AppFailed,
}

impl Event {
    fn code(self) -> &'static str {
        match self {
            Self::Deployed => "deployed",
            Self::RolledBack => "rolled_back",
            Self::Started => "started",
            Self::DeploymentFailed => "deployment_failed",
            Self::RollbackFailed => "rollback_failed",
            Self::StartFailed => "start_failed",
            Self::Warned => "app_warning",
            Self::AppFailed => "app_error",
        }
    }

    fn level(self) -> &'static str {
        match self {
            Self::Deployed | Self::RolledBack | Self::Started => "info",
            Self::Warned => "warn",
            Self::DeploymentFailed | Self::RollbackFailed | Self::StartFailed | Self::AppFailed => {
                "error"
            }
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::Deployed => "the version was deployed and is live",
            Self::RolledBack => "the version is live again",
            Self::Started => "the version started with the server",
            Self::DeploymentFailed => "the deployment failed",
            Self::RollbackFailed => "the rollback failed",
            Self::StartFailed => "the version did not start with the server",
            Self::Warned => "the app gave a warning, which is on the output of the server",
            Self::AppFailed => "the app failed while it ran",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reason {
    /// The archive, its files or its manifest.
    InvalidApp,
    /// A grant is missing, or a secret cannot be read.
    NotAllowed,
    NoHandler,
    TooSlow,
    Script,
    Stopped,
    /// The tag of the release has another content in the feed.
    TagReplaced,
    Database,
    /// The change may have been made.
    Unconfirmed,
}

impl Reason {
    fn code(self) -> &'static str {
        match self {
            Self::InvalidApp => "invalid_app",
            Self::NotAllowed => "not_allowed",
            Self::NoHandler => "no_handler",
            Self::TooSlow => "start_too_slow",
            Self::Script => "script_error",
            Self::Stopped => "stopped",
            Self::TagReplaced => "tag_replaced",
            Self::Database => "database_failed",
            Self::Unconfirmed => "unconfirmed",
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::InvalidApp => "the archive, its files or its `neocloud.json` are refused",
            Self::NotAllowed => {
                "a grant is missing or a secret cannot be read: review the access of the app"
            }
            Self::NoHandler => "it ended without a handler for requests",
            Self::TooSlow => "it had no handler for requests in time",
            Self::Script => "a script raised an error",
            Self::Stopped => "it stopped",
            Self::TagReplaced => "the tag of the release has another content now",
            Self::Database => "the database of the server fails",
            Self::Unconfirmed => "the database of the server did not confirm the change",
        }
    }
}

/// Why something failed, without what the app or the database has said about it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Failure {
    reason: Reason,
    location: Option<Location>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Location {
    file: String,
    line: usize,
}

impl From<Reason> for Failure {
    fn from(reason: Reason) -> Self {
        Self {
            reason,
            location: None,
        }
    }
}

impl Failure {
    /// Of an error that a script of the app has raised. Of its text, this takes only the place, if that is one in the app.
    pub fn of_script(app: &App, problem: &str) -> Self {
        Self {
            reason: Reason::Script,
            location: Location::read(app, problem),
        }
    }

    pub fn view(&self) -> Value {
        let mut view = json!({
            "reason": self.reason.code(),
            "message": self.reason.message(),
        });
        self.add_location(&mut view);
        view
    }

    fn add_location(&self, view: &mut Value) {
        if let Some(Location { file, line }) = &self.location {
            view["location"] = json!({ "file": file, "line": line });
        }
    }
}

impl Location {
    /// A script can raise any text, so this has to be a line that there is.
    fn read(app: &App, problem: &str) -> Option<Self> {
        let problem = problem
            .strip_prefix("./")
            .or_else(|| problem.strip_prefix('/'))?;
        let (file, rest) = problem.split_once(':')?;
        let (line, _) = rest.split_once(':')?;
        let line = line.parse::<usize>().ok()?;
        let content = app.files.get(file)?;
        let lines = content.split(|&byte| byte == b'\n').count();
        let is_there = file.len() <= LONGEST_PATH && (1..=lines).contains(&line);
        is_there.then(|| Self {
            file: file.to_owned(),
            line,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    /// Counts from 1 for each app, so a gap shows that some were left out.
    id: u64,
    at: String,
    /// `None` if it had none yet.
    version: Option<Version>,
    event: Event,
    failure: Option<Failure>,
}

impl Entry {
    pub fn view(&self) -> Value {
        let mut view = json!({
            "id": self.id,
            "at": self.at,
            "level": self.event.level(),
            "event": self.event.code(),
            "version": self.version.map(Version::number),
            "message": self.event.message(),
        });
        if let Some(failure) = &self.failure {
            let (event, reason) = (self.event.message(), failure.reason.message());
            view["message"] = json!(format!("{event}: {reason}"));
            view["reason"] = json!(failure.reason.code());
            failure.add_location(&mut view);
        }
        view
    }
}

#[derive(Default)]
pub struct Logs(Mutex<Journals>);

#[derive(Default)]
struct Journals {
    by_app: BTreeMap<Name, Journal>,
    /// See [`Logs::lifetime`]. Apart from the journals, so that an app that runs keeps its own when its journal goes because there are too many.
    lifetimes: BTreeMap<Name, Weak<()>>,
    uses: u64,
}

#[derive(Default)]
struct Journal {
    last_id: u64,
    last_use: u64,
    /// The newest is the last one, also in `reports`.
    changes: VecDeque<Entry>,
    reports: VecDeque<Entry>,
}

impl Journals {
    fn open(&mut self, app: &Name) -> &mut Journal {
        if !self.by_app.contains_key(app) && self.by_app.len() >= MOST_APPS {
            let oldest = self.by_app.iter().min_by_key(|(_, own)| own.last_use);
            if let Some(oldest) = oldest.map(|(name, _)| name.clone()) {
                self.by_app.remove(&oldest);
            }
        }
        self.uses += 1;
        let journal = self.by_app.entry(app.clone()).or_default();
        journal.last_use = self.uses;
        journal
    }
}

impl Journal {
    fn entry(&mut self, version: Option<Version>, event: Event, failure: Option<Failure>) -> Entry {
        self.last_id += 1;
        Entry {
            id: self.last_id,
            at: utc(SystemTime::now()),
            version,
            event,
            failure,
        }
    }
}

fn add(entries: &mut VecDeque<Entry>, entry: Entry, most: usize) {
    if entries.len() == most {
        entries.pop_front();
    }
    entries.push_back(entry);
}

impl Logs {
    /// From now on, [`Self::report`] keeps what this app does.
    pub fn open(&self, app: &Name) {
        self.lock().open(app);
    }

    /// For [`Self::report`]. The same for all versions of an app while something holds it, until [`Self::remove`]. A later app of that name gets another one.
    pub fn lifetime(&self, app: &Name) -> Arc<()> {
        let mut journals = self.lock();
        let lifetimes = &mut journals.lifetimes;
        lifetimes.retain(|_, lifetime| lifetime.strong_count() > 0);
        if let Some(lifetime) = lifetimes.get(app).and_then(Weak::upgrade) {
            return lifetime;
        }
        let lifetime = Arc::new(());
        lifetimes.insert(app.clone(), Arc::downgrade(&lifetime));
        lifetime
    }

    /// Something that an operator or the start of the server has done with an app.
    pub fn change(
        &self,
        app: &Name,
        version: Option<Version>,
        event: Event,
        failure: Option<Failure>,
    ) {
        let mut journals = self.lock();
        let journal = journals.open(app);
        let entry = journal.entry(version, event, failure);
        add(&mut journal.changes, entry, MOST_CHANGES);
    }

    /// Something that an app does while it runs. Nothing is kept of one that was removed, whose last requests may still run, also if its name is used again.
    pub fn report(
        &self,
        app: &Name,
        lifetime: &Arc<()>,
        version: Option<Version>,
        event: Event,
        failure: Option<Failure>,
    ) {
        let mut journals = self.lock();
        let current = journals.lifetimes.get(app);
        if current.is_none_or(|current| current.as_ptr() != Arc::as_ptr(lifetime)) {
            return;
        }
        if let Some(journal) = journals.by_app.get_mut(app) {
            let entry = journal.entry(version, event, failure);
            add(&mut journal.reports, entry, MOST_REPORTS);
        }
    }

    pub fn remove(&self, app: &Name) {
        let mut journals = self.lock();
        journals.by_app.remove(app);
        journals.lifetimes.remove(app);
    }

    /// The newest first. `None` if nothing is known of such an app.
    pub fn read(&self, app: &Name, limit: usize) -> Option<Vec<Entry>> {
        let journals = self.lock();
        let journal = journals.by_app.get(app)?;
        let entries = journal.changes.iter().chain(&journal.reports);
        let mut entries: Vec<_> = entries.cloned().collect();
        entries.sort_unstable_by_key(|entry| Reverse(entry.id));
        entries.truncate(limit);
        Some(entries)
    }

    /// The last change, if that failed.
    pub fn problem(&self, app: &Name) -> Option<Entry> {
        let journals = self.lock();
        let last = journals.by_app.get(app)?.changes.back()?;
        last.failure.is_some().then(|| last.clone())
    }

    fn lock(&self) -> MutexGuard<'_, Journals> {
        // Nothing panics while it is locked.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Such as `2026-12-29T04:47:06Z`, as PostgreSQL writes the times of versions.
fn utc(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let (days, second) = (seconds / 86_400, seconds % 86_400);
    // Years begin in March here, so that a leap day is the last one, and 400 of them always have the same number of days.
    let days = days + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let (month, is_next_year) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    let year = era * 400 + year + is_next_year;
    let (hour, minute, second) = (second / 3600, second / 60 % 60, second % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::app::{AppFiles, MAIN};

    use super::*;

    fn name(name: &str) -> Name {
        Name::new(name).unwrap()
    }

    fn ids(logs: &Logs, app: &str, limit: usize) -> Option<Vec<u64>> {
        let entries = logs.read(&name(app), limit)?;
        Some(entries.iter().map(|entry| entry.id).collect())
    }

    #[test]
    fn times_are_those_of_the_calendar() {
        for (seconds, expected) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_400, "2000-02-29T00:00:00Z"),
            (1_798_519_626, "2026-12-29T04:47:06Z"),
        ] {
            assert_eq!(utc(UNIX_EPOCH + Duration::from_secs(seconds)), expected);
        }
    }

    #[test]
    fn a_failure_has_the_place_and_nothing_else_of_an_error() {
        let files = [(MAIN, "one\ntwo\n"), ("lib/page.luau", "one")];
        let files = files.map(|(path, content)| (path.to_owned(), content.into()));
        let app = App::new(name("shop"), AppFiles::from(BTreeMap::from(files))).unwrap();
        for (problem, place) in [
            ("./main.luau:2: hunter2", Some(("main.luau", 2))),
            ("/lib/page.luau:1: hunter2", Some(("lib/page.luau", 1))),
            ("./main.luau:0: hunter2", None),
            ("./main.luau:4711: hunter2", None),
            ("./hunter2:1: no", None),
            ("main.luau:1: hunter2", None),
            ("./main.luau:hunter2", None),
            ("hunter2", None),
        ] {
            let view = Failure::of_script(&app, problem).view();
            assert!(!view.to_string().contains("hunter2"), "{view}");
            let expected = place.map(|(file, line)| json!({ "file": file, "line": line }));
            assert_eq!(view.get("location"), expected.as_ref(), "{problem}");
        }
    }

    #[test]
    fn what_an_app_does_does_not_push_out_its_changes() {
        let logs = Logs::default();
        let shop = name("shop");
        let failure = || Some(Failure::from(Reason::Script));
        logs.change(&shop, None, Event::DeploymentFailed, failure());
        let lifetime = logs.lifetime(&shop);
        for _ in 0..3 * MOST_REPORTS {
            logs.report(&shop, &lifetime, None, Event::AppFailed, failure());
        }
        let all = ids(&logs, "shop", MOST_ENTRIES).unwrap();
        assert_eq!(all.len(), MOST_REPORTS + 1);
        assert_eq!(all.last(), Some(&1));
        assert!(all.is_sorted_by(|one, next| one > next));
        assert_eq!(ids(&logs, "shop", 2), Some(vec![151, 150]));

        for _ in 0..2 * MOST_CHANGES {
            logs.change(&shop, Some(Version::FIRST), Event::Deployed, None);
        }
        let all = ids(&logs, "shop", usize::MAX).unwrap();
        assert_eq!(all.len(), MOST_ENTRIES);
    }

    #[test]
    fn a_problem_lasts_until_a_change_succeeds() {
        let logs = Logs::default();
        let shop = name("shop");
        assert!(logs.problem(&shop).is_none());
        let failure = Some(Reason::NoHandler.into());
        logs.change(&shop, None, Event::DeploymentFailed, failure);
        logs.report(&shop, &logs.lifetime(&shop), None, Event::Warned, None);
        assert_eq!(logs.problem(&shop).unwrap().id, 1);
        logs.change(&shop, Some(Version::FIRST), Event::RolledBack, None);
        assert!(logs.problem(&shop).is_none());
    }

    #[test]
    fn apps_that_are_gone_or_too_many_leave_nothing() {
        let logs = Logs::default();
        let shop = name("shop");
        logs.open(&shop);
        let lifetime = logs.lifetime(&shop);
        logs.report(&shop, &lifetime, None, Event::Warned, None);
        logs.remove(&shop);
        logs.report(&shop, &lifetime, None, Event::Warned, None);
        assert_eq!(ids(&logs, "shop", 1), None);

        for number in 0..=MOST_APPS {
            logs.open(&name(&format!("app{number}")));
            logs.open(&name("app0"));
        }
        assert_eq!(logs.lock().by_app.len(), MOST_APPS);
        assert!(ids(&logs, "app0", 1).is_some());
        assert_eq!(ids(&logs, "app1", 1), None);
    }

    #[test]
    fn an_app_that_runs_reports_again_after_its_journal_was_one_too_many() {
        let logs = Logs::default();
        let shop = name("shop");
        logs.open(&shop);
        let lifetime = logs.lifetime(&shop);
        for number in 0..MOST_APPS {
            logs.open(&name(&format!("app{number}")));
        }
        logs.report(&shop, &lifetime, None, Event::Warned, None);
        assert_eq!(ids(&logs, "shop", 1), None);

        let failure = Some(Reason::NoHandler.into());
        logs.change(&shop, None, Event::DeploymentFailed, failure);
        logs.report(&shop, &lifetime, None, Event::Warned, None);
        assert_eq!(ids(&logs, "shop", 10), Some(vec![2, 1]));
    }
}
