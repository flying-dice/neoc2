//! Scripts with other VMs, for what `requirements/features/020-run-a-module-in-another-vm.feature` leaves out.

use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use tempfile::TempDir;

fn neoc(folder: &Path) -> Command {
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.args(["-A", "main.luau"]).current_dir(folder);
    neoc.env_remove("NEOC_ALLOW");
    neoc
}

/// Runs `main.luau` in this folder. Returns its status, and what it prints and tells of errors.
fn run(folder: &Path) -> (Option<i32>, String) {
    let output = neoc(folder).output().unwrap();
    let shown = [output.stdout, output.stderr].concat();
    let shown = String::from_utf8(shown).unwrap().replace("\r\n", "\n");
    (output.status.code(), shown)
}

/// Lute's own test starts them with functions that are not built yet, so this takes the two files out of it.
#[test]
fn the_scripts_of_lutes_test_pass() {
    let test =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/lute/tests/lute/vm.test.luau");
    let test = fs::read_to_string(test).unwrap();
    let sources = test.split("[[").skip(1);
    let sources: Vec<_> = sources
        .map(|source| source.split_once("]]").unwrap().0)
        .collect();
    let [child, parent] = sources[..] else {
        panic!("Lute's test has changed")
    };
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("child_vm.luau"), child).unwrap();
    fs::write(dir.path().join("main.luau"), parent).unwrap();
    assert_eq!(run(dir.path()), (Some(0), String::new()));
}

/// What C++ does at a usual end of the process would take away what these still use, mostly when they raise errors.
#[test]
fn a_script_can_exit_while_other_vms_are_busy() {
    let dir = TempDir::new().unwrap();
    let busy = "return { work = function() while true do pcall(error) end end }";
    fs::write(dir.path().join("busy.luau"), busy).unwrap();
    let main = "local task, vm = require('@lute/task'), require('@lute/vm')
        for _ = 1, 4 do task.spawn(vm.create('./busy').work) end
        print('closed')
        require('@lute/process').exit(3)";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    for _ in 0..20 {
        assert_eq!(run(dir.path()), (Some(3), "closed\n".to_owned()));
    }
}

/// The other VM waits for somebody to read what it prints, and holds the output meanwhile.
#[test]
fn a_script_can_exit_while_nobody_reads_what_another_vm_prints() {
    let dir = TempDir::new().unwrap();
    let prints = "return { print = function() while true do print('pears') end end }";
    fs::write(dir.path().join("prints.luau"), prints).unwrap();
    let main = "local task = require('@lute/task')
        task.spawn(require('@lute/vm').create('./prints').print)
        task.wait(0.5)
        require('@lute/process').exit(3)";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    let mut neoc = neoc(dir.path());
    let mut running = neoc.stdout(Stdio::piped()).spawn().unwrap();
    let unread = running.stdout.take();
    assert_eq!(running.wait().unwrap().code(), Some(3));
    drop(unread);
}

/// The other VM prints nothing, so `exit` waits for the reader, as without it.
#[test]
fn a_slow_reader_gets_all_output_of_a_script_that_exits() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("idle.luau"), "return { idle = print }").unwrap();
    // More than a pipe on Linux holds, by less than C keeps back.
    let main = "local idle = require('@lute/vm').create('./idle')
        print(string.rep('x', 65536 + 1000))
        require('@lute/process').exit(3)";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    let mut neoc = neoc(dir.path());
    let running = neoc.stdout(Stdio::piped()).spawn().unwrap();
    thread::sleep(Duration::from_secs(6));
    let output = running.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(output.stdout.trim_ascii_end().len(), 65536 + 1000);
}

/// `require` starts where the script has started, also in a VM that comes later.
#[test]
fn a_script_that_changes_its_directory_still_finds_its_modules() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("pears.luau"),
        "return { count = function() return 3 end }",
    )
    .unwrap();
    let main = "require('@rust/std').env.set_current_dir('/')
        print(require('@lute/vm').create('./pears').count())";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    assert_eq!(run(dir.path()), (Some(0), "3\n".to_owned()));
}

/// A file belongs to the VM that opened it. Its handle is a table with a number, which can be copied.
#[test]
fn a_file_handle_from_another_vm_is_no_other_file() {
    let dir = TempDir::new().unwrap();
    let writer = "local fs = require('@lute/fs')
        local log = fs.open('log', 'w')
        return { write = function(file) fs.write(file, 'pears') end }";
    fs::write(dir.path().join("writer.luau"), writer).unwrap();
    let main = "local write = require('@lute/vm').create('./writer').write
        print(pcall(write, require('@lute/fs').open('report', 'w')))";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    let (status, shown) = run(dir.path());
    assert_eq!(status, Some(0), "{shown}");
    assert!(
        shown.starts_with("false\t") && shown.contains("closed"),
        "{shown}"
    );
    assert_eq!(fs::read(dir.path().join("log")).unwrap(), b"");
}
