use std::io::ErrorKind;

use super::*;

#[test]
fn only_the_end_of_a_line_loses_its_carriage_return() {
    let unix = with_unix_lines(b"a\r\nb\rc\n\r\r\n\r".to_vec());
    assert_eq!(unix, b"a\nb\rc\n\r\n\r");
}

#[test]
fn an_unknown_output_starts_nothing() {
    let refused = run(b"no such program", vec![], None, vec![], "pears").unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::InvalidInput);
}

#[cfg(unix)]
fn read_within(command: &str, size: usize) -> std::io::Result<[Vec<u8>; 2]> {
    let mut program = Command::new("sh")
        .args(["-c", command])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (stdout, stderr) = (program.stdout.take(), program.stderr.take());
    let output = read_both(stdout.unwrap(), stderr.unwrap(), size);
    // If it has ended already, that is just as good.
    let _ = program.kill();
    program.wait().unwrap();
    output
}

/// It would never end by itself.
#[cfg(unix)]
#[test]
fn a_program_that_writes_too_much_is_an_error_at_once() {
    let refused = read_within("exec yes", 1000).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::FileTooLarge);
}

/// What it leaves behind has nobody to write to any more, which ends it.
#[cfg(unix)]
#[test]
fn both_outputs_are_closed_after_an_error() {
    let folder = tempfile::TempDir::new().unwrap();
    let ended = folder.path().join("ended");
    let command = format!(
        "(trap '' PIPE; while echo more >&2 2>/dev/null; do sleep 0.01; done; : > '{}') & exec yes",
        ended.display()
    );
    read_within(&command, 1 << 20).unwrap_err();
    let mut waits = 0;
    while !ended.exists() {
        waits += 1;
        assert!(waits < 1000);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[cfg(unix)]
#[test]
fn both_outputs_can_be_as_long_as_allowed() {
    let written = read_within("echo out; echo err >&2", 4).unwrap();
    assert_eq!(written, [b"out\n", b"err\n"]);
    let long = "head -c 1000000 /dev/zero";
    let [stdout, stderr] = read_within(&format!("{long} >&2; {long}"), 1_000_000).unwrap();
    assert_eq!([stdout.len(), stderr.len()], [1_000_000; 2]);
}

#[test]
fn a_command_that_no_system_takes_is_not_copied() {
    let long = vec![b'x'; 1 << 20];
    let refused = run(
        b"no such program",
        vec![&long; 1 << 16],
        None,
        vec![],
        "default",
    );
    assert_eq!(refused.unwrap_err().kind(), ErrorKind::ArgumentListTooLong);
    let refused = run(
        b"no such program",
        vec![b""; 1 << 20],
        None,
        vec![],
        "default",
    );
    assert_eq!(refused.unwrap_err().kind(), ErrorKind::ArgumentListTooLong);
    let refused = run_in_shell(b"exit", None, None, vec![&long; 1 << 16], "default");
    assert_eq!(refused.unwrap_err().kind(), ErrorKind::ArgumentListTooLong);
}

#[cfg(unix)]
#[test]
fn a_program_says_how_it_ended() {
    let ended = |command: &[u8]| {
        run_in_shell(
            command,
            Some(b"/bin/sh"),
            Some(b"/"),
            vec![b"PEARS", b"3"],
            "default",
        )
        .unwrap()
    };
    let (status, signal, stdout, stderr) = ended(b"pwd; echo $PEARS >&2; exit 41");
    assert_eq!((status, signal), (Some(41), None));
    assert_eq!((&*stdout, &*stderr), (&b"/\n"[..], &b"3\n"[..]));
    let (status, signal, ..) = ended(b"kill -9 $$");
    assert_eq!((status, signal), (None, Some(9)));
}

/// Otherwise a program that reads would wait for ever.
#[cfg(unix)]
#[test]
fn a_program_whose_output_is_taken_finds_nothing_to_read() {
    let (status, _, stdout, _) = run(b"cat", vec![], None, vec![], "default").unwrap();
    assert_eq!((status, &*stdout), (Some(0), &b""[..]));
}

/// `cmd.exe` takes the first and the last quote away from some commands.
#[cfg(windows)]
#[test]
fn a_shell_gets_every_quote_of_a_command() {
    let system = env::var("SystemRoot").unwrap();
    let command = format!(r#""{system}\System32\where.exe" "cmd.exe" "where.exe""#);
    let (status, _, stdout, _) =
        run_in_shell(command.as_bytes(), None, None, vec![], "default").unwrap();
    assert_eq!(status, Some(0));
    assert!(String::from_utf8_lossy(&stdout).contains("where.exe"));
}
