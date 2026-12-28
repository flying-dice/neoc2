use std::{fs, time::Duration};
#[cfg(target_os = "linux")]
use std::{io::Write, path::Path};

use tempfile::tempdir;
use tokio::time::timeout;

use super::*;

/// The names and what happened to them, without what is there more than once in a row. How often a system tells of one change differs.
async fn changes(group: &WatchGroup, watcher: &Watcher, last: &str) -> Vec<String> {
    let mut found = all_changes(group, last).await;
    found.retain(|(number, _)| *number == watcher.number());
    let mut found: Vec<_> = found.into_iter().map(|(_, change)| change).collect();
    found.dedup();
    found
}

/// Until the last one of what was told at once is `last`.
async fn all_changes(group: &WatchGroup, last: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    while found.last().is_none_or(|(_, change)| change != last) {
        let next = timeout(Duration::from_secs(20), next_changes(group.number())).await;
        found.extend(told(next.expect(last)));
    }
    found
}

fn told(changes: Result<Option<Found>, Error>) -> Vec<(usize, String)> {
    let ((watchers, names), kinds) = changes.unwrap().unwrap();
    let changes = names.into_iter().zip(kinds);
    let changes =
        changes.map(|(name, kind)| format!("{} {kind}", String::from_utf8(name).unwrap()));
    let numbers = watchers.iter().map(|number| number.parse().unwrap());
    numbers.zip(changes).collect()
}

#[tokio::test]
async fn changes_in_a_folder_have_their_name() {
    let folder = tempdir().unwrap();
    let group = new_watch_group().unwrap();
    let folder = folder.path();
    fs::create_dir(folder.join("below")).unwrap();
    let watcher = group.watch(folder.to_str().unwrap().as_bytes()).unwrap();
    fs::write(folder.join("pears"), "").unwrap();
    assert_eq!(
        changes(&group, &watcher, "pears rename").await,
        ["pears rename"]
    );
    #[cfg(target_os = "linux")]
    {
        // One change only: `fs::write` empties the file first, and the system can tell of that on its own.
        let mut pears = fs::OpenOptions::new()
            .append(true)
            .open(folder.join("pears"))
            .unwrap();
        pears.write_all(b"3").unwrap();
        assert_eq!(
            changes(&group, &watcher, "pears change").await,
            ["pears change"]
        );
        // What is in a folder below does not count.
        fs::write(folder.join("below/plums"), "3").unwrap();
        fs::rename(folder.join("pears"), folder.join("apples")).unwrap();
        let expected = ["pears rename", "apples rename"];
        assert_eq!(changes(&group, &watcher, "apples rename").await, expected);
    }
}

#[tokio::test]
async fn a_closed_watcher_ends_the_one_who_waits() {
    let folder = tempdir().unwrap();
    let group = new_watch_group().unwrap();
    let path = folder.path().to_str().unwrap().as_bytes();
    let closed = |watcher: usize| vec![(watcher, " closed".to_owned())];
    let watcher = group.watch(path).unwrap();
    let (next, hears_more) = tokio::join!(next_changes(group.number()), async { watcher.close() });
    assert!(!hears_more);
    assert_eq!(told(next), closed(watcher.number()));
    assert!(next_changes(group.number()).await.unwrap().is_none());

    let watcher = group.watch(path).unwrap();
    // What has happened before does not count either.
    fs::write(folder.path().join("pears"), "").unwrap();
    let number = watcher.number();
    drop(watcher);
    assert_eq!(told(next_changes(group.number()).await), closed(number));
    assert!(next_changes(group.number()).await.unwrap().is_none());
}

/// Nobody has to ask for changes before that.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_closed_watcher_asks_the_system_for_nothing() {
    let folder = tempdir().unwrap();
    let group = new_watch_group().unwrap();
    let path = folder.path().to_str().unwrap().as_bytes();
    let watcher = group.watch(path).unwrap();
    assert!(lock(&watcher.source).is_some());
    watcher.close();
    assert!(lock(&watcher.source).is_none());
}

#[tokio::test]
async fn who_stops_waiting_can_wait_again() {
    let folder = tempdir().unwrap();
    let group = new_watch_group().unwrap();
    let folder = folder.path();
    let watcher = group.watch(folder.to_str().unwrap().as_bytes()).unwrap();
    let nothing = timeout(Duration::from_millis(10), next_changes(group.number())).await;
    assert!(nothing.is_err());
    fs::write(folder.join("pears"), "").unwrap();
    assert_eq!(
        changes(&group, &watcher, "pears rename").await,
        ["pears rename"]
    );
}

#[test]
fn what_is_not_there_cannot_be_watched() {
    let folder = tempdir().unwrap();
    let group = new_watch_group().unwrap();
    let path = folder.path().join("pears");
    let error = group
        .watch(path.to_str().unwrap().as_bytes())
        .err()
        .unwrap();
    assert_eq!(error.to_string(), "no such file or directory");
}

/// Linux allows one user only 128 of what tells of changes, unless they share it.
#[tokio::test]
async fn many_can_watch_the_same_folder() {
    let folder = tempdir().unwrap();
    let group = new_watch_group().unwrap();
    let folder = folder.path();
    let watcher = || group.watch(folder.to_str().unwrap().as_bytes()).unwrap();
    let watchers: Vec<_> = (0..300).map(|_| watcher()).collect();
    let (first, others) = watchers.split_first().unwrap();
    first.close();
    told(next_changes(group.number()).await);
    fs::write(folder.join("pears"), "").unwrap();
    let mut missing: BTreeSet<_> = others.iter().map(Watcher::number).collect();
    while !missing.is_empty() {
        for (watcher, change) in all_changes(&group, "pears rename").await {
            assert_ne!(watcher, first.number());
            assert_eq!(change, "pears rename");
            missing.remove(&watcher);
        }
    }
}

/// Each has its own changes, and its own name for a file with several.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn groups_do_not_mix() {
    let folder = tempdir().unwrap();
    let group = new_watch_group().unwrap();
    let other = new_watch_group().unwrap();
    let [pears, plums] = ["pears", "plums"].map(|name| folder.path().join(name));
    fs::write(&pears, "").unwrap();
    fs::hard_link(&pears, &plums).unwrap();
    let watcher = |group: &WatchGroup, path: &Path| {
        let watcher = group.watch(path.to_str().unwrap().as_bytes());
        watcher.unwrap()
    };
    let first = watcher(&group, &pears);
    let second = watcher(&other, &plums);
    fs::write(&pears, "3").unwrap();
    assert_eq!(
        changes(&group, &first, "pears change").await,
        ["pears change"]
    );
    assert_eq!(
        changes(&other, &second, "plums change").await,
        ["plums change"]
    );

    first.close();
    told(next_changes(group.number()).await);
    let again = watcher(&group, &plums);
    fs::write(&pears, "33").unwrap();
    assert_eq!(
        changes(&group, &again, "plums change").await,
        ["plums change"]
    );
    let number = other.number();
    drop(other);
    assert!(next_changes(number).await.is_err());
}

/// All groups share what tells of changes, and it can be behind.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_new_group_hears_only_of_what_comes_after_it() {
    let folder = tempdir().unwrap();
    let folder = folder.path();
    let group = new_watch_group().unwrap();
    let other = new_watch_group().unwrap();
    let path = folder.to_str().unwrap().as_bytes();
    for number in 0..200 {
        let first = group.watch(path).unwrap();
        let [before, after] = ["before", "after"].map(|name| format!("{name}{number}"));
        fs::create_dir(folder.join(before)).unwrap();
        let second = other.watch(path).unwrap();
        fs::create_dir(folder.join(&after)).unwrap();
        let after = format!("{after} rename");
        assert_eq!(changes(&other, &second, &after).await, [after]);
        first.close();
        second.close();
        told(next_changes(other.number()).await);
    }
}

/// The system takes a while to end what tells of changes, and allows only so many.
#[cfg(target_os = "linux")]
#[test]
fn a_script_can_watch_again_and_again() {
    let folder = tempdir().unwrap();
    let group = new_watch_group().unwrap();
    for _ in 0..3000 {
        let watcher = group.watch(folder.path().to_str().unwrap().as_bytes());
        watcher.unwrap().close();
    }
}

/// The system gives several to one read, and there are more here than are read at once.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn no_change_is_lost_when_many_come_at_once() {
    let folder = tempdir().unwrap();
    let group = new_watch_group().unwrap();
    let folder = folder.path();
    let _watcher = group.watch(folder.to_str().unwrap().as_bytes()).unwrap();
    const COUNT: usize = 5000;
    // Without a write, there is one change for each. Nothing is read until all are there, or the first read would find only a few.
    let shared = lock(&platform::SHARED).clone().unwrap();
    let followers = lock(&shared.followers);
    for number in 0..COUNT {
        fs::create_dir(folder.join(number.to_string())).unwrap();
    }
    drop(followers);
    let mut names = BTreeSet::new();
    while names.len() < COUNT {
        let next = timeout(Duration::from_secs(20), next_changes(group.number())).await;
        let next = next.unwrap_or_else(|_| panic!("only {} of {COUNT}", names.len()));
        names.extend(told(next));
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn all_watchers_hear_of_a_change_before_the_next_one() {
    let folder = tempdir().unwrap();
    let group = new_watch_group().unwrap();
    let folder = folder.path();
    let [from, to] = ["from", "to"].map(|name| folder.join(name));
    fs::create_dir(&from).unwrap();
    fs::create_dir(&to).unwrap();
    fs::write(from.join("pears"), "").unwrap();
    let watcher = |path: &Path| group.watch(path.to_str().unwrap().as_bytes()).unwrap();
    // Not in the order of what happens.
    let watchers = [watcher(&to), watcher(&from), watcher(&from)];
    let [new, first, second] = watchers.each_ref().map(Watcher::number);
    fs::rename(from.join("pears"), from.join("plums")).unwrap();
    fs::rename(from.join("plums"), to.join("plums")).unwrap();
    fs::rename(to.join("plums"), to.join("last")).unwrap();
    let expected = [
        (first, "pears rename"),
        (second, "pears rename"),
        (first, "plums rename"),
        (second, "plums rename"),
        (first, "plums rename"),
        (second, "plums rename"),
        (new, "plums rename"),
        (new, "plums rename"),
        (new, "last rename"),
    ];
    let expected = expected.map(|(watcher, change)| (watcher, change.to_owned()));
    assert_eq!(all_changes(&group, "last rename").await, expected);
}

/// As for Windows itself, and libuv.
#[cfg(windows)]
#[tokio::test]
async fn a_file_is_known_in_upper_and_lower_case() {
    let folder = tempdir().unwrap();
    let group = new_watch_group().unwrap();
    let folder = folder.path();
    fs::write(folder.join("Pears.txt"), "").unwrap();
    let watcher = group
        .watch(folder.join("pears.TXT").to_str().unwrap().as_bytes())
        .unwrap();
    fs::write(folder.join("plums.txt"), "3").unwrap();
    fs::remove_file(folder.join("Pears.txt")).unwrap();
    let found = changes(&group, &watcher, "pears.TXT rename").await;
    assert_eq!(found.last().unwrap(), "pears.TXT rename");
    assert!(found.iter().all(|change| change.starts_with("pears.TXT ")));
}

/// A file for each change would take long, so the queue gets them directly.
#[tokio::test]
async fn very_many_changes_come_in_parts_also_for_a_watcher_that_is_closed_meanwhile() {
    const WATCHERS: usize = 300;
    const CHANGES: usize = 100;

    let folder = tempdir().unwrap();
    let group = new_watch_group().unwrap();
    let path = folder.path().to_str().unwrap().as_bytes();
    let watchers: Vec<_> = (0..WATCHERS).map(|_| group.watch(path).unwrap()).collect();
    let numbers: Vec<_> = watchers.iter().map(Watcher::number).collect();
    group.queue.add((0..CHANGES).map(|number| Happened {
        watchers: Arc::new(numbers.clone()),
        change: Change {
            name: number.to_string().into_bytes(),
            is_content: false,
            is_name: true,
        },
    }));
    let mut all = Vec::new();
    while all.len() < WATCHERS * CHANGES {
        let some = told(next_changes(group.number()).await);
        assert!(some.len() <= MOST_AT_ONCE + WATCHERS, "{}", some.len());
        all.extend(some);
        // It hears of the rest all the same, and says so each time.
        let is_all = all.len() >= WATCHERS * CHANGES;
        assert_eq!(watchers[0].close(), !is_all);
    }
    // It comes with the last part.
    assert_eq!(all.pop().unwrap(), (numbers[0], " closed".to_owned()));
    let expected = (0..CHANGES).flat_map(|change| {
        let of_one = |&watcher: &usize| (watcher, format!("{change} rename"));
        numbers.iter().map(of_one).collect::<Vec<_>>()
    });
    assert!(all.into_iter().eq(expected));
}
