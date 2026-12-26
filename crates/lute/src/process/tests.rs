use std::io::ErrorKind;

use super::*;

#[test]
fn only_the_end_of_a_line_loses_its_carriage_return() {
    let unix = with_unix_lines(b"a\r\nb\rc\n\r\r\n\r".to_vec());
    assert_eq!(unix, b"a\nb\rc\n\r\n\r");
}

#[test]
fn an_unknown_output_starts_nothing() {
    let refused = wait_for(run(b"no such program", vec![], None, vec![], "pears")).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::InvalidInput);
    let long = "pears".repeat(1000);
    let refused = wait_for(run(b"no such program", vec![], None, vec![], &long)).unwrap_err();
    assert!(refused.to_string().len() < 1000);
}

/// Every variable that this program has.
fn variables() -> Vec<Vec<u8>> {
    crate::environment::all().unwrap()
}

#[cfg(unix)]
fn in_shell(command: &str) -> Result<Finished, Error> {
    let variables = variables();
    let variables = variables.iter().map(Vec::as_slice).collect();
    wait_for(run_in_shell(
        command.as_bytes(),
        Some(b"/bin/sh"),
        None,
        variables,
        "default",
    ))
}

fn wait_for<T>(work: impl Future<Output = T>) -> T {
    runtime().block_on(work)
}

fn runtime() -> tokio::runtime::Runtime {
    let mut builder = tokio::runtime::Builder::new_current_thread();
    builder.enable_all().build().unwrap()
}

/// What `sh` writes, with a limit for each output.
#[cfg(unix)]
fn output_within(command: &str, size: usize) -> Result<[Vec<u8>; 2], Error> {
    wait_for(async {
        let mut shell = tokio::process::Command::new("sh");
        shell.args(["-c", command]).kill_on_drop(true);
        shell.stdout(Stdio::piped()).stderr(Stdio::piped());
        let (_, output) = output_of(shell.spawn().unwrap(), size).await?;
        Ok(output)
    })
}

/// It would never end by itself.
#[cfg(unix)]
#[test]
fn a_program_that_writes_too_much_is_an_error_at_once() {
    let refused = output_within("exec yes", 1000).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::FileTooLarge);
}

#[cfg(unix)]
#[test]
fn both_outputs_can_be_as_long_as_allowed() {
    let written = output_within("echo out; echo err >&2", 4).unwrap();
    assert_eq!(written, [b"out\n", b"err\n"]);
    let long = "head -c 1000000 /dev/zero";
    let [stdout, stderr] = output_within(&format!("{long} >&2; {long}"), 1_000_000).unwrap();
    assert_eq!([stdout.len(), stderr.len()], [1_000_000; 2]);
}

/// As in Lute. What the program itself has written is all there.
#[cfg(unix)]
#[test]
fn nobody_waits_for_what_a_program_leaves_behind() {
    let start = std::time::Instant::now();
    for left_behind in ["sleep 30", "yes"] {
        let command = format!("head -c 60000 /dev/zero; {left_behind} & exit 3");
        let (status, _, stdout, _) = in_shell(&command).unwrap();
        assert_eq!(status, Some(3));
        assert!(stdout.iter().filter(|byte| **byte == 0).count() == 60_000);
    }
    assert!(start.elapsed().as_secs() < 20);
}

/// As in Lute, a script that no longer waits does not end the program. But its runtime does.
#[cfg(unix)]
#[test]
fn a_program_goes_on_until_the_runtime_ends() {
    let folder = tempfile::TempDir::new().unwrap();
    let place = |name: &str| folder.path().join(name);
    let start = |name: &str| {
        let command = format!("sleep 0.2; : > '{}'", place(name).display());
        async move {
            let run = run_in_shell(command.as_bytes(), None, None, vec![], "none");
            let short = std::time::Duration::from_millis(50);
            assert!(tokio::time::timeout(short, run).await.is_err());
        }
    };
    let runtime = runtime();
    runtime.block_on(async {
        start("goes on").await;
        while !place("goes on").exists() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        start("ends").await;
    });
    drop(runtime);
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(!place("ends").exists());
}

/// On Windows, also in a console that has hidden ones.
#[test]
fn a_program_takes_every_variable_that_is_listed() {
    let variables = variables();
    let variables: Vec<_> = variables.iter().map(Vec::as_slice).collect();
    set_variables(&mut Command::new("no such program"), &variables).unwrap();
}

#[test]
fn a_program_gets_no_name_without_a_value() {
    let variables: [&[u8]; 3] = [b"A", b"3", b"B"];
    let refused = set_variables(&mut Command::new("no such program"), &variables).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::InvalidInput);
}

#[test]
fn a_zero_byte_starts_no_program() {
    let variables: Vec<&[u8]> = vec![b"A", b"3\0"];
    let refused = wait_for(run(b"no such program", vec![], None, variables, "none"));
    assert_eq!(refused.unwrap_err().kind(), ErrorKind::InvalidInput);
}

#[test]
fn an_error_of_the_system_has_the_words_of_lute() {
    let refused = wait_for(run(b"no such program", vec![], None, vec![], "none")).unwrap_err();
    let text = refused.to_string();
    let reason = text.strip_prefix("Failed to spawn process: ").unwrap();
    assert!(reason.starts_with(|first: char| first.is_ascii_lowercase()));
    assert!(!reason.contains("os error"), "{reason}");
}

#[test]
fn a_command_that_no_system_takes_is_not_copied() {
    let long = vec![b'x'; 1 << 20];
    let refused = wait_for(run(
        b"no such program",
        vec![&long; 1 << 16],
        None,
        vec![],
        "default",
    ));
    assert_eq!(refused.unwrap_err().kind(), ErrorKind::ArgumentListTooLong);
    let refused = wait_for(run(
        b"no such program",
        vec![b""; MAX_SIZE_OF_COMMAND / size_of::<usize>()],
        None,
        vec![],
        "default",
    ));
    assert_eq!(refused.unwrap_err().kind(), ErrorKind::ArgumentListTooLong);
    let refused = wait_for(run_in_shell(
        b"exit",
        None,
        None,
        vec![&long; 1 << 16],
        "default",
    ));
    assert_eq!(refused.unwrap_err().kind(), ErrorKind::ArgumentListTooLong);
    let path = vec![b'x'; MAX_SIZE_OF_COMMAND];
    for (shell, directory) in [(Some(&*path), None), (None, Some(&*path))] {
        let refused = wait_for(run_in_shell(b"exit", shell, directory, vec![], "default"));
        assert_eq!(refused.unwrap_err().kind(), ErrorKind::ArgumentListTooLong);
    }
    let refused = wait_for(run(
        b"no such program",
        vec![],
        Some(&path),
        vec![],
        "default",
    ));
    assert_eq!(refused.unwrap_err().kind(), ErrorKind::ArgumentListTooLong);
}

#[cfg(unix)]
#[test]
fn a_program_says_how_it_ended() {
    let ended = |command: &[u8]| {
        wait_for(run_in_shell(
            command,
            Some(b"/bin/sh"),
            Some(b"/"),
            vec![b"PEARS", b"3"],
            "default",
        ))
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
    let (status, _, stdout, _) = wait_for(run(b"cat", vec![], None, vec![], "default")).unwrap();
    assert_eq!((status, &*stdout), (Some(0), &b""[..]));
}

/// `cmd.exe` takes the first and the last quote away from some commands.
#[cfg(windows)]
#[test]
fn a_shell_gets_every_quote_of_a_command() {
    let system = env::var("SystemRoot").unwrap();
    let command = format!(r#""{system}\System32\where.exe" "cmd.exe" "where.exe""#);
    let (status, _, stdout, _) = wait_for(run_in_shell(
        command.as_bytes(),
        None,
        None,
        vec![],
        "default",
    ))
    .unwrap();
    assert_eq!(status, Some(0));
    assert!(String::from_utf8_lossy(&stdout).contains("where.exe"));
}
