use std::{io::ErrorKind, time::Duration};

use tempfile::TempDir;

use super::*;

/// As a script waits for it.
fn wait<T>(answer: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread().build();
    runtime.unwrap().block_on(answer)
}

/// As a script opens it.
async fn open(path: &[u8], mode: &str) -> Result<usize, Error> {
    let opened = super::open(path, mode).await?;
    take(opened.handle);
    Ok(opened.handle)
}

/// A path in this folder, as a script would pass it.
fn within(folder: &TempDir, name: &str) -> Vec<u8> {
    folder
        .path()
        .join(name)
        .into_os_string()
        .into_encoded_bytes()
}

fn put(path: &[u8], contents: &[u8]) {
    let file = wait(open(path, "w")).unwrap();
    wait(write(file, contents)).unwrap();
    wait(close(file)).unwrap();
}

#[cfg(unix)]
fn contents(path: &[u8]) -> Vec<u8> {
    let file = wait(open(path, "r")).unwrap();
    let contents = wait(read(file)).unwrap();
    wait(close(file)).unwrap();
    contents
}

fn kind_of_error<T>(result: Result<T, Error>) -> Option<ErrorKind> {
    result.err().map(|error| error.kind())
}

/// What the modes do is compared with Lute itself, in `tests/lute-1.0.0/fs.luau` of `neoc-cli`.
#[test]
fn a_mode_with_another_letter_is_an_error() {
    let folder = TempDir::new().unwrap();
    let opened = wait(open(&within(&folder, "file"), "wb"));
    assert_eq!(kind_of_error(opened), Some(ErrorKind::InvalidInput));
    assert!(!wait(exists(&within(&folder, "file"))).unwrap());
}

#[test]
fn a_closed_handle_never_leads_to_another_file() {
    let folder = TempDir::new().unwrap();
    let path = within(&folder, "file");
    let closed = wait(open(&path, "w")).unwrap();
    wait(close(closed)).unwrap();
    let other = wait(open(&path, "w")).unwrap();
    assert_ne!(closed, other);
    let is_closed = Some(ErrorKind::InvalidInput);
    assert_eq!(kind_of_error(wait(read(closed))), is_closed);
    assert_eq!(kind_of_error(wait(write(closed, b""))), is_closed);
    assert_eq!(kind_of_error(wait(close(closed))), is_closed);
    wait(close(other)).unwrap();
}

#[test]
fn a_file_that_no_script_takes_is_closed() {
    let folder = TempDir::new().unwrap();
    let opened = wait(super::open(&within(&folder, "file"), "w")).unwrap();
    let handle = opened.handle;
    assert!(is_open(handle));
    drop(opened);
    assert!(!is_open(handle));
}

#[test]
fn a_file_with_more_than_a_text_can_have_is_an_error() {
    let folder = TempDir::new().unwrap();
    let path = within(&folder, "file");
    put(&path, b"content");
    for (size, expected) in [(6, Some(ErrorKind::FileTooLarge)), (7, None)] {
        let file = fs::File::open(path_of(&path).unwrap()).unwrap();
        let read = read_rest_within(&file, Vec::new(), size);
        assert_eq!(read.err().map(|error| error.kind()), expected);
    }
}

/// On Windows, whoever runs it must be allowed to make links.
#[test]
fn removing_a_link_to_a_folder_keeps_the_folder() {
    let folder = TempDir::new().unwrap();
    let (target, link) = (within(&folder, "target"), within(&folder, "link"));
    wait(create_directory(&target)).unwrap();
    wait(symlink(&target, &link)).unwrap();
    wait(remove(&link)).unwrap();
    assert!(!wait(exists(&link)).unwrap());
    assert!(wait(exists(&target)).unwrap());
}

#[cfg(unix)]
#[test]
fn links_and_names_that_are_not_utf_8_work() {
    let folder = TempDir::new().unwrap();
    let mut odd = within(&folder, "odd");
    odd.push(0xff);
    put(&odd, b"content");
    let link = within(&folder, "link");
    wait(symlink(b"odd\xff", &link)).unwrap();
    assert_eq!(contents(&link), b"content");
    let listed = wait(list_directory(&within(&folder, ""))).unwrap();
    assert_eq!(listed, [&b"link"[..], b"link", b"odd\xff", b"file"]);
}

#[test]
fn a_time_before_1970_has_a_second_below_0_and_counts_on_from_it() {
    let before = |time: Duration| since_1970(UNIX_EPOCH - time);
    assert_eq!(before(Duration::from_secs(2)), (-2, 0));
    // Windows counts in 100 nanoseconds.
    assert_eq!(before(Duration::from_nanos(100)), (-1, 999_999_900));
    let after = UNIX_EPOCH + Duration::new(3, 500);
    assert_eq!(since_1970(after), (3, 500));
}

#[cfg(unix)]
#[test]
fn a_copy_has_the_permissions_of_the_file() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let folder = TempDir::new().unwrap();
    let (source, target) = (within(&folder, "source"), within(&folder, "target"));
    // With content, Linux takes the 4 away again, unless the administrator copies it.
    put(&source, b"");
    put(&target, b"longer than that");
    let file = fs::File::open(path_of(&source).unwrap()).unwrap();
    file.set_permissions(fs::Permissions::from_mode(0o4751))
        .unwrap();
    let long_ago = UNIX_EPOCH - Duration::from_millis(1_500);
    file.set_times(
        fs::FileTimes::new()
            .set_accessed(long_ago)
            .set_modified(long_ago),
    )
    .unwrap();
    wait(copy(&source, &target)).unwrap();
    let about = fs::metadata(path_of(&target).unwrap()).unwrap();
    assert_eq!(about.mode() & 0o7777, 0o4751);
    assert_eq!(about.accessed().unwrap(), long_ago);
    assert_eq!(contents(&target), b"");
}

/// `/proc/version` is on a file system that notes none. Lute has 0 then.
#[cfg(target_os = "linux")]
#[test]
fn a_file_without_a_time_of_creation_has_0() {
    let (_, (_, times)) = wait(metadata(b"/proc/version")).unwrap();
    assert_eq!(times[..2], ["0", "0"]);
    assert_ne!(times[4], "0");
}

/// A file of `/sys` says that it has 4096 bytes, and has fewer.
#[cfg(target_os = "linux")]
#[test]
fn a_copy_that_ends_too_early_is_an_error_and_leaves_nothing() {
    let folder = TempDir::new().unwrap();
    let target = within(&folder, "target");
    let copied = wait(copy(b"/sys/kernel/uevent_seqnum", &target));
    assert_eq!(kind_of_error(copied), Some(ErrorKind::UnexpectedEof));
    assert!(!wait(exists(&target)).unwrap());
}

/// A path can be most of the memory that there is, and the system refuses it anyway.
#[test]
fn only_the_start_of_a_path_that_is_too_long_is_copied() {
    for text in ["x", "ä", "€", "🍐"] {
        for before in ["", "x", "xx", "xxx"] {
            let path = before.to_owned() + &text.repeat(MAX_PATH_SIZE);
            let start = path_of(path.as_bytes()).unwrap();
            let size = start.as_os_str().len();
            assert!((MAX_PATH_SIZE - 3..=MAX_PATH_SIZE).contains(&size));
            assert!(path.starts_with(start.to_str().unwrap()));
            assert_eq!(
                kind_of_error(wait(exists(path.as_bytes()))),
                Some(ErrorKind::InvalidFilename)
            );
        }
    }
    // The first path is still what the system looks at first.
    let long = vec![b'x'; MAX_PATH_SIZE + 1];
    let copied = wait(copy(b"no such file", &long));
    assert_eq!(kind_of_error(copied), Some(ErrorKind::NotFound));
}

#[cfg(windows)]
#[test]
fn the_null_device_is_there() {
    for name in [&b"NUL"[..], b"nul", br"\\.\NUL"] {
        assert!(wait(exists(name)).unwrap());
        assert_eq!(wait(file_type(name)).unwrap(), "char");
        let ((kind, size), (is_readonly, times)) = wait(metadata(name)).unwrap();
        assert_eq!((&*kind, size, is_readonly), ("char", 0.0, false));
        assert_eq!(times, ["0"; 6]);
    }
}

/// This opens the pipe on both ends, and each end waits for the other.
#[cfg(unix)]
#[test]
fn others_go_on_while_a_file_opens() {
    let folder = TempDir::new().unwrap();
    let pipe = within(&folder, "pipe");
    let made = std::process::Command::new("mkfifo")
        .arg(path_of(&pipe).unwrap())
        .status();
    assert!(made.unwrap().success());
    wait(async {
        let (reading, writing) = tokio::join!(open(&pipe, "r"), open(&pipe, "w"));
        let (reading, writing) = (reading.unwrap(), writing.unwrap());
        write(writing, b"content").await.unwrap();
        close(writing).await.unwrap();
        assert_eq!(read(reading).await.unwrap(), b"content");
    });
    close_all();
}

#[test]
fn a_thread_does_not_get_at_the_files_of_another() {
    let folder = TempDir::new().unwrap();
    let file = wait(open(&within(&folder, "file"), "w")).unwrap();
    let there = std::thread::spawn(move || kind_of_error(wait(write(file, b""))));
    assert_eq!(there.join().unwrap(), Some(ErrorKind::InvalidInput));
    wait(close(file)).unwrap();
}
