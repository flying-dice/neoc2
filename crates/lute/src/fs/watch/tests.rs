use std::{fs, io::Write, time::Duration};

use tempfile::tempdir;
use tokio::time::timeout;

use super::*;

/// The names and what happened to them, without what is there more than once in a row. How often a system tells of one change differs.
async fn changes(watcher: &Watcher, last: &str) -> Vec<String> {
    let mut found = Vec::new();
    while found.last().is_none_or(|change| change != last) {
        let next = timeout(Duration::from_secs(20), next_changes(watcher.number())).await;
        let (names, kinds) = next.expect(last).unwrap().unwrap();
        for (name, kind) in names.into_iter().zip(kinds) {
            found.push(format!("{} {kind}", String::from_utf8(name).unwrap()));
        }
        found.dedup();
    }
    found
}

#[tokio::test]
async fn changes_in_a_folder_have_their_name() {
    let folder = tempdir().unwrap();
    let folder = folder.path();
    fs::create_dir(folder.join("below")).unwrap();
    let watcher = watch(folder.to_str().unwrap().as_bytes()).unwrap();
    fs::write(folder.join("pears"), "").unwrap();
    assert_eq!(changes(&watcher, "pears rename").await, ["pears rename"]);
    #[cfg(target_os = "linux")]
    {
        // One change only: `fs::write` empties the file first, and the system can tell of that on its own.
        let mut pears = fs::OpenOptions::new()
            .append(true)
            .open(folder.join("pears"))
            .unwrap();
        pears.write_all(b"3").unwrap();
        assert_eq!(changes(&watcher, "pears change").await, ["pears change"]);
        // What is in a folder below does not count.
        fs::write(folder.join("below/plums"), "3").unwrap();
        fs::rename(folder.join("pears"), folder.join("apples")).unwrap();
        let expected = ["pears rename", "apples rename"];
        assert_eq!(changes(&watcher, "apples rename").await, expected);
    }
}

#[tokio::test]
async fn a_closed_watcher_ends_the_one_who_waits() {
    let folder = tempdir().unwrap();
    let path = folder.path().to_str().unwrap().as_bytes();
    let watcher = watch(path).unwrap();
    let number = watcher.number();
    let (next, ()) = tokio::join!(next_changes(number), async { watcher.close() });
    assert!(next.unwrap().is_none());
    assert!(matches!(next_changes(number).await, Err(Error::Closed)));

    let watcher = watch(path).unwrap();
    let number = watcher.number();
    drop(watcher);
    assert!(next_changes(number).await.unwrap().is_none());
}

#[test]
fn what_is_not_there_cannot_be_watched() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("pears");
    let error = watch(path.to_str().unwrap().as_bytes()).err().unwrap();
    assert_eq!(error.to_string(), "no such file or directory");
}

/// Linux allows one user only 128 of what tells of changes, unless they share it.
#[tokio::test]
async fn many_can_watch_the_same_folder() {
    let folder = tempdir().unwrap();
    let folder = folder.path();
    let watcher = || watch(folder.to_str().unwrap().as_bytes()).unwrap();
    let watchers: Vec<_> = (0..300).map(|_| watcher()).collect();
    let (first, others) = watchers.split_first().unwrap();
    first.close();
    assert!(next_changes(first.number()).await.unwrap().is_none());
    fs::write(folder.join("pears"), "").unwrap();
    for watcher in others {
        assert_eq!(changes(watcher, "pears rename").await, ["pears rename"]);
    }
}
