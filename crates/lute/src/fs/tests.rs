use std::io::ErrorKind;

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

type Open = fn(&[u8], &str) -> Result<usize, Error>;

#[test]
fn a_mode_says_what_happens_to_the_file() {
    let folder = TempDir::new().unwrap();
    let path = within(&folder, "file");
    for (open, mode, expected) in [
        (open_to_write as Open, "w", "new"),
        (open_to_write, "a", "contentnew"),
        (open_to_read_and_write, "r", "newtent"),
        (open_to_read_and_write, "w", "new"),
        (open_to_read_and_write, "a", "contentnew"),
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
        (open_to_read_and_write, "w", None, None),
        (open_to_read_and_write, "a", None, None),
        (open_to_read_and_write, "x", None, Some(AlreadyExists)),
        (open_to_read_and_write, "r", Some(NotFound), None),
        (
            open_to_read_and_write,
            "rb",
            Some(InvalidInput),
            Some(InvalidInput),
        ),
    ] {
        let _ = std::fs::remove_file(path_of(&path).unwrap());
        assert_eq!(kind_of_error(open(&path, mode)), if_there_is_none, "{mode}");
        put(&path, b"");
        assert_eq!(kind_of_error(open(&path, mode)), if_there_is_one, "{mode}");
    }
    remove(&path).unwrap();
    assert_eq!(kind_of_error(open_to_read(&path)), Some(NotFound));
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
    let file = open_to_read_and_write(&path, "r").unwrap();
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

/// Looking whether both are one file must not open the target, which waits for whoever writes to it.
#[cfg(unix)]
#[test]
fn a_file_is_copied_to_a_pipe_that_someone_reads() {
    let folder = TempDir::new().unwrap();
    let (source, pipe) = (folder.path().join("file"), folder.path().join("pipe"));
    std::fs::write(&source, "content").unwrap();
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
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
#[test]
fn removing_a_link_to_a_folder_keeps_the_folder() {
    let folder = TempDir::new().unwrap();
    let (target, link) = (within(&folder, "target"), within(&folder, "link"));
    create_directory(&target).unwrap();
    symlink(b"target", &link).unwrap();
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
