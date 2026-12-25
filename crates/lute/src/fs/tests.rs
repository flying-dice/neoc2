use std::{io::ErrorKind, time::Duration};

use tempfile::TempDir;

use super::*;

/// A path in this folder, as a script would pass it.
fn within(folder: &TempDir, name: &str) -> Vec<u8> {
    folder
        .path()
        .join(name)
        .into_os_string()
        .into_encoded_bytes()
}

fn put(path: &[u8], contents: &[u8]) {
    fill(open_to_write(path, "w"), contents);
}

fn fill(opened: Result<usize, Error>, contents: &[u8]) {
    let file = opened.unwrap();
    write(file, contents).unwrap();
    close(file).unwrap();
}

fn contents(path: &[u8]) -> Vec<u8> {
    let file = open_to_read(path).unwrap();
    let contents = read(file).unwrap();
    close(file).unwrap();
    contents
}

fn kind_of_error<T>(result: Result<T, Error>) -> Option<ErrorKind> {
    result.err().map(|error| error.kind())
}

/// Closes the file if it did open.
fn kind_of_error_to_open(opened: Result<usize, Error>) -> Option<ErrorKind> {
    kind_of_error(opened.and_then(close))
}

type Open = fn(&[u8], &str) -> Result<usize, Error>;

#[test]
fn a_mode_says_what_happens_to_the_file() {
    let folder = TempDir::new().unwrap();
    let path = within(&folder, "file");
    for (open, mode, expected) in [
        (open_to_write as Open, "w", "new"),
        (open_to_write, "a", "contentnew"),
        (open_to_read_and_write, "r+", "newtent"),
        (open_to_read_and_write, "w+", "new"),
        (open_to_read_and_write, "a+", "contentnew"),
    ] {
        put(&path, b"content");
        fill(open(&path, mode), b"new");
        assert_eq!(contents(&path), expected.as_bytes(), "{mode}");
    }
}

#[test]
fn a_mode_says_whether_the_file_must_be_there() {
    use ErrorKind::{AlreadyExists, InvalidInput, NotFound};

    let folder = TempDir::new().unwrap();
    let path = within(&folder, "file");
    for (open, mode, if_there_is_none, if_there_is_one) in [
        (open_to_write as Open, "w", None, None),
        (open_to_write, "a", None, None),
        (open_to_write, "x", None, Some(AlreadyExists)),
        (open_to_write, "r", Some(InvalidInput), Some(InvalidInput)),
        (open_to_read_and_write, "w+", None, None),
        (open_to_read_and_write, "a+", None, None),
        (open_to_read_and_write, "x+", None, Some(AlreadyExists)),
        (open_to_read_and_write, "r+", Some(NotFound), None),
        (
            open_to_read_and_write,
            "rb+",
            Some(InvalidInput),
            Some(InvalidInput),
        ),
    ] {
        let _ = std::fs::remove_file(path_of(&path).unwrap());
        assert_eq!(
            kind_of_error_to_open(open(&path, mode)),
            if_there_is_none,
            "{mode}"
        );
        put(&path, b"");
        assert_eq!(
            kind_of_error_to_open(open(&path, mode)),
            if_there_is_one,
            "{mode}"
        );
    }
    remove(&path).unwrap();
    assert_eq!(kind_of_error_to_open(open_to_read(&path)), Some(NotFound));
}

#[test]
fn a_file_is_only_open_for_what_it_was_opened_for() {
    let folder = TempDir::new().unwrap();
    let path = within(&folder, "file");
    let file = open_to_write(&path, "w").unwrap();
    assert!(read(file).is_err());
    close(file).unwrap();
    let file = open_to_read(&path).unwrap();
    assert!(write(file, b"no").is_err());
    close(file).unwrap();
    let file = open_to_read_and_write(&path, "r+").unwrap();
    write(file, b"yes").unwrap();
    read(file).unwrap();
    close(file).unwrap();
}

#[test]
fn a_closed_handle_never_leads_to_another_file() {
    let folder = TempDir::new().unwrap();
    let path = within(&folder, "file");
    let closed = open_to_write(&path, "w").unwrap();
    close(closed).unwrap();
    let other = open_to_write(&path, "w").unwrap();
    assert_ne!(closed, other);
    assert_eq!(kind_of_error(read(closed)), Some(ErrorKind::InvalidInput));
    assert_eq!(
        kind_of_error(write(closed, b"")),
        Some(ErrorKind::InvalidInput)
    );
    assert_eq!(kind_of_error(close(closed)), Some(ErrorKind::InvalidInput));
    close(other).unwrap();
}

#[test]
fn a_file_copied_onto_itself_stays_whole() {
    let folder = TempDir::new().unwrap();
    let path = within(&folder, "file");
    put(&path, b"content");
    copy(&path, &path).unwrap();
    let second_name = within(&folder, "second name");
    link(&path, &second_name).unwrap();
    copy(&path, &second_name).unwrap();
    assert_eq!(contents(&path), b"content");
}

#[cfg(unix)]
#[test]
fn a_file_that_nobody_may_write_can_be_copied_onto_itself() {
    use std::os::unix::fs::PermissionsExt;

    let folder = TempDir::new().unwrap();
    let path = within(&folder, "file");
    put(&path, b"content");
    std::fs::set_permissions(
        folder.path().join("file"),
        std::fs::Permissions::from_mode(0o444),
    )
    .unwrap();
    copy(&path, &path).unwrap();
    assert_eq!(contents(&path), b"content");
}

#[test]
fn a_file_that_is_open_to_read_does_not_even_take_nothing() {
    let folder = TempDir::new().unwrap();
    let path = within(&folder, "file");
    put(&path, b"content");
    let file = open_to_read(&path).unwrap();
    assert!(write(file, b"").is_err());
    assert!(write(file, b"more").is_err());
    close(file).unwrap();
}

#[test]
fn a_file_with_more_than_a_text_can_have_is_an_error() {
    let folder = TempDir::new().unwrap();
    let path = within(&folder, "file");
    put(&path, b"content");
    for (size, expected) in [(6, Some(ErrorKind::FileTooLarge)), (7, None)] {
        let file = open_to_read(&path).unwrap();
        assert_eq!(kind_of_error(read_all_within(file, size)), expected);
        close(file).unwrap();
    }
}

#[cfg(unix)]
fn make_pipe(path: &Path) {
    let made = std::process::Command::new("mkfifo").arg(path).status();
    assert!(made.unwrap().success());
}

/// Nobody writes to it, so opening it without `O_NONBLOCK` would wait for ever.
#[cfg(unix)]
#[test]
fn a_pipe_is_not_copied() {
    let folder = TempDir::new().unwrap();
    let pipe = within(&folder, "pipe");
    make_pipe(path_of(&pipe).unwrap());
    let refused = kind_of_error(copy(&pipe, &within(&folder, "copy")));
    assert_eq!(refused, Some(ErrorKind::InvalidInput));
}

#[test]
fn a_copy_replaces_all_of_a_longer_file() {
    let folder = TempDir::new().unwrap();
    let (short, long) = (within(&folder, "short"), within(&folder, "long"));
    put(&short, b"short");
    put(&long, b"longer than that");
    copy(&short, &long).unwrap();
    assert_eq!(contents(&long), b"short");
}

#[test]
fn a_folder_is_not_copied_not_even_onto_itself() {
    let folder = TempDir::new().unwrap();
    let path = within(&folder, "");
    assert!(copy(&path, &path).is_err());
    assert!(copy(&path, &within(&folder, "copy")).is_err());
    assert!(!exists(&within(&folder, "copy")).unwrap());
}

#[cfg(unix)]
fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;

    std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

#[cfg(unix)]
fn put_with_mode(path: &Path, content: &str, mode: u32) {
    std::fs::write(path, content).unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
    std::fs::set_permissions(path, mode).unwrap();
}

#[cfg(unix)]
#[test]
fn a_new_copy_gets_the_permissions_of_the_source() {
    use std::os::unix::fs::OpenOptionsExt;

    let folder = TempDir::new().unwrap();
    let source = folder.path().join("source");
    put_with_mode(&source, "#!/bin/sh", 0o4751);
    copy(&within(&folder, "source"), &within(&folder, "new")).unwrap();
    // The umask takes the same from both.
    let expected = folder.path().join("expected");
    let mut options = OpenOptions::new();
    options.write(true).create_new(true).mode(0o751);
    options.open(&expected).unwrap();
    assert_eq!(mode_of(&folder.path().join("new")), mode_of(&expected));
}

/// The old one stays for whoever has it open, or another name for it. Windows can refuse this while it is open.
#[cfg(unix)]
#[test]
fn a_copy_takes_the_place_of_a_file() {
    let folder = TempDir::new().unwrap();
    let old = folder.path().join("old");
    std::fs::write(folder.path().join("source"), "new").unwrap();
    std::fs::write(&old, "mine").unwrap();
    std::fs::hard_link(&old, folder.path().join("other name")).unwrap();
    let mut open_before = File::open(&old).unwrap();
    copy(&within(&folder, "source"), &within(&folder, "old")).unwrap();
    assert_eq!(std::fs::read(&old).unwrap(), b"new");
    let mut seen = String::new();
    open_before.read_to_string(&mut seen).unwrap();
    assert_eq!(seen, "mine");
    assert_eq!(contents(&within(&folder, "other name")), b"mine");
    // Nothing is left over.
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 3);
}

#[cfg(unix)]
#[test]
fn a_copy_makes_the_file_that_a_link_waits_for() {
    let folder = TempDir::new().unwrap();
    std::fs::write(folder.path().join("source"), "new").unwrap();
    std::fs::create_dir(folder.path().join("releases")).unwrap();
    let links = [("current", "releases/latest"), ("releases/latest", "app")];
    for (link, target) in links {
        std::os::unix::fs::symlink(target, folder.path().join(link)).unwrap();
    }
    copy(&within(&folder, "source"), &within(&folder, "current")).unwrap();
    for (link, target) in links {
        let target_now = std::fs::read_link(folder.path().join(link)).unwrap();
        assert_eq!(target_now, Path::new(target));
    }
    assert_eq!(contents(&within(&folder, "releases/app")), b"new");
}

#[cfg(unix)]
#[test]
fn a_copy_over_a_file_has_the_permissions_of_the_source() {
    let folder = TempDir::new().unwrap();
    let (source, old) = (folder.path().join("source"), folder.path().join("old"));
    put_with_mode(&source, "new", 0o600);
    put_with_mode(&old, "mine", 0o644);
    std::os::unix::fs::symlink("old", folder.path().join("link")).unwrap();
    copy(&within(&folder, "source"), &within(&folder, "link")).unwrap();
    assert_eq!(
        std::fs::read_link(folder.path().join("link")).unwrap(),
        Path::new("old")
    );
    assert_eq!(
        (contents(&within(&folder, "old")), mode_of(&old)),
        (b"new".to_vec(), 0o600)
    );
}

#[cfg(unix)]
#[test]
fn a_copy_in_another_group_shows_nobody_more() {
    for (mode, expected) in [
        (0o644, 0o644),
        (0o640, 0o600),
        (0o604, 0o600),
        (0o664, 0o644),
        (0o755, 0o755),
        (0o750, 0o700),
    ] {
        assert_eq!(mode_in_another_group(mode), expected, "{mode:o}");
    }
}

#[cfg(windows)]
#[test]
fn a_new_copy_of_a_file_that_is_read_only_is_too() {
    let folder = TempDir::new().unwrap();
    let source = folder.path().join("source");
    std::fs::write(&source, "content").unwrap();
    let mut permissions = std::fs::metadata(&source).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&source, permissions).unwrap();
    copy(&within(&folder, "source"), &within(&folder, "new")).unwrap();
    let copied = std::fs::metadata(folder.path().join("new")).unwrap();
    assert!(copied.permissions().readonly());
}

#[test]
fn an_error_names_both_paths() {
    let folder = TempDir::new().unwrap();
    let (source, target) = (within(&folder, "source"), within(&folder, "target"));
    let message = copy(&source, &target).unwrap_err().to_string();
    let paths = ["source", "target"].map(|name| folder.path().join(name).display().to_string());
    assert!(message.starts_with(&format!(
        "Error copying file {} to {}: ",
        paths[0], paths[1]
    )));
}

#[test]
fn a_thread_does_not_get_at_the_files_of_another() {
    let folder = TempDir::new().unwrap();
    let file = open_to_write(&within(&folder, "file"), "w").unwrap();
    let there = std::thread::spawn(move || kind_of_error(write(file, b"")));
    assert_eq!(there.join().unwrap(), Some(ErrorKind::InvalidInput));
    close(file).unwrap();
}

/// Nothing may open the pipe to read from it too, because that waits for whoever writes to it.
#[cfg(unix)]
#[test]
fn a_file_is_copied_to_a_pipe_that_someone_reads() {
    let folder = TempDir::new().unwrap();
    let (source, pipe) = (folder.path().join("file"), folder.path().join("pipe"));
    std::fs::write(&source, "content").unwrap();
    make_pipe(&pipe);
    let reader = std::thread::spawn({
        let pipe = pipe.clone();
        move || std::fs::read(pipe).unwrap()
    });
    copy(
        source.as_os_str().as_encoded_bytes(),
        pipe.as_os_str().as_encoded_bytes(),
    )
    .unwrap();
    assert_eq!(reader.join().unwrap(), b"content");
}

#[test]
fn a_folder_lists_names_and_types_in_order() {
    let folder = TempDir::new().unwrap();
    put(&within(&folder, "c"), b"");
    create_directory(&within(&folder, "b")).unwrap();
    put(&within(&folder, "A"), b"");
    let listed = list_directory(&within(&folder, "")).unwrap();
    assert_eq!(listed, [&b"A"[..], b"file", b"b", b"dir", b"c", b"file"]);
}

/// On Windows, whoever runs it must be allowed to make links.
#[cfg(any(unix, windows))]
#[test]
fn removing_a_link_to_a_folder_keeps_the_folder() {
    let folder = TempDir::new().unwrap();
    let (target, link) = (within(&folder, "target"), within(&folder, "link"));
    create_directory(&target).unwrap();
    symlink(b"target", &link).unwrap();
    let remove = if cfg!(windows) {
        remove_directory
    } else {
        remove
    };
    remove(&link).unwrap();
    assert!(!exists(&link).unwrap());
    assert!(exists(&target).unwrap());
}

#[cfg(unix)]
#[test]
fn links_and_names_that_are_not_utf_8_work() {
    let folder = TempDir::new().unwrap();
    let mut odd = within(&folder, "odd");
    odd.push(0xff);
    put(&odd, b"content");
    let link = within(&folder, "link");
    symlink(b"odd\xff", &link).unwrap();
    assert_eq!(contents(&link), b"content");
    assert_eq!(file_type(&link).unwrap(), "file");
    let listed = list_directory(&within(&folder, "")).unwrap();
    assert_eq!(listed, [&b"link"[..], b"link", b"odd\xff", b"file"]);
    remove(&odd).unwrap();
    assert!(!exists(&link).unwrap());
}

/// Windows counts in steps of 100 nanoseconds.
#[test]
fn a_time_goes_as_far_as_its_number() {
    const STEP: i64 = 100;

    let limit = Duration::from_nanos(i64::MIN.unsigned_abs());
    let step = Duration::from_nanos(STEP.unsigned_abs());
    for (time, expected) in [
        (UNIX_EPOCH - limit - step, i64::MIN),
        (UNIX_EPOCH - step, -STEP),
        (UNIX_EPOCH + step, STEP),
        (UNIX_EPOCH + limit + step, i64::MAX),
    ] {
        assert_eq!(nanoseconds_since_1970(time), expected);
    }
}

#[cfg(unix)]
#[test]
fn a_time_reaches_both_limits_of_its_number() {
    let limit = Duration::from_nanos(i64::MIN.unsigned_abs());
    let nanosecond = Duration::from_nanos(1);
    assert_eq!(nanoseconds_since_1970(UNIX_EPOCH - limit), i64::MIN);
    assert_eq!(
        nanoseconds_since_1970(UNIX_EPOCH + (limit - nanosecond)),
        i64::MAX
    );
}
