//! Scripts with other VMs, for what `requirements/features/020-run-a-module-in-another-vm.feature` leaves out.

#[cfg(target_os = "linux")]
mod example_library;

use std::{fs, path::Path, process::Command};

use tempfile::TempDir;

/// Runs `main.luau` in this folder. Returns its status, and what it prints and tells of errors.
fn run(folder: &Path) -> (Option<i32>, String) {
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.args(["-A", "main.luau"]).current_dir(folder);
    neoc.env_remove("NEOC_ALLOW");
    let output = neoc.output().unwrap();
    let shown = [output.stdout, output.stderr].concat();
    let shown = String::from_utf8(shown).unwrap().replace("\r\n", "\n");
    (output.status.code(), shown)
}

/// To run `main.luau` in this folder where a mistake would hold up all tests.
#[cfg(target_os = "linux")]
fn neoc_with_deadline(folder: &Path) -> Command {
    let mut neoc = Command::new("timeout");
    neoc.args(["20", env!("CARGO_BIN_EXE_neoc"), "-A", "main.luau"]);
    neoc.env_remove("NEOC_ALLOW").current_dir(folder);
    neoc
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

/// Each reads from a pipe until nobody holds its other end, which is for another VM: a sibling, one of its own, or the one that has created it, with a file
/// of Lute or of Rust.
#[cfg(target_os = "linux")]
#[test]
fn vms_that_wait_for_each_other_do_not_hold_up_the_end() {
    let dir = TempDir::new().unwrap();
    let path = dir.path();
    let made = Command::new("mkfifo").arg(path.join("pipe")).status();
    assert!(made.unwrap().success());
    let pipe = "local fs, task = require('@lute/fs'), require('@lute/task')
        return {
            read_later = function() task.defer(function() fs.read(fs.open('pipe')) end) end,
            hold = function() local pipe = fs.open('pipe', 'w') fs.write(fs.open('held', 'w'), 'yes') task.wait(0.5) fs.close(pipe) end,
            read_from_own = function() task.spawn(require('@lute/vm').create('./pipe').hold) fs.read(fs.open('pipe')) end,
        }";
    fs::write(path.join("pipe.luau"), pipe).unwrap();
    let sibling_writer = "create('./pipe').read_later() task.spawn(create('./pipe').hold)";
    let hold = "fs.write(fs.open('held', 'w'), 'yes')";
    let creator_with_file_of_lute =
        format!("create('./pipe').read_later() KEPT = fs.open('pipe', 'w') {hold}");
    let creator_with_file_of_rust = format!(
        "create('./pipe').read_later() KEPT = require('@rust/std').fs.File.create('pipe') {hold}"
    );
    let own_child_writer = "task.spawn(create('./pipe').read_from_own)";
    // As in Lute, an error is only for the status if nothing else is left to do.
    for (start, status) in [
        (sibling_writer, 0),
        (own_child_writer, 0),
        (&*creator_with_file_of_lute, 1),
        (&*creator_with_file_of_rust, 1),
    ] {
        let main = format!(
            "local fs, task = require('@lute/fs'), require('@lute/task')
            local create = require('@lute/vm').create
            {start}
            while not fs.exists('held') do task.wait(0.01) end
            task.wait(0.1)
            fs.remove('held')
            error('own', 0)"
        );
        fs::write(path.join("main.luau"), main).unwrap();
        let output = neoc_with_deadline(path).output().unwrap();
        let shown = String::from_utf8(output.stderr).unwrap();
        assert_eq!(
            (output.status.code(), shown.lines().next()),
            (Some(status), Some("own")),
            "{start}"
        );
        // Nothing failed in another VM.
        assert_eq!(shown.matches("stacktrace:").count(), 1, "{shown}");
    }
}

/// As in Lute, those calls still run, so their arguments are kept. All of them would need 640 MB, so some calls fail. The tables are small enough to fail at any step.
#[cfg(target_os = "linux")]
#[test]
fn a_busy_vm_can_get_more_calls_than_there_is_memory_for() {
    let other = "return { work = function() while true do end end, take = function() end }";
    // The first error starts the thread that writes them, which needs memory too.
    let main = "task.spawn(error, 'one')
        task.spawn(other.work)
        local bytes, tables = buffer.create(8 * 1024 * 1024), {}
        for place = 1, 5000 do tables[place] = { place } end
        local function call(value) coroutine.close(task.spawn(other.take, value)) end
        for _ = 1, 80 do pcall(call, bytes) end
        for _ = 1, 20 do pcall(call, tables) end";
    let errors = errors_without_memory(other, main);
    assert!(
        errors.contains("Failed to copy arguments between VMs"),
        "{errors}"
    );
}

/// The caller takes none of them before there is no memory for the next.
#[cfg(target_os = "linux")]
#[test]
fn a_vm_can_fail_with_more_errors_than_there_is_memory_for() {
    let other = "local open = require('@lute/fs').open
        local count = 0
        return {
            fail = function()
                count += 1
                if count == 80 then open('done', 'w') end
                error(string.rep('x', 8 * 1024 * 1024), 0)
            end,
        }";
    let main = "local exists = require('@lute/fs').exists
        for _ = 1, 80 do task.spawn(pcall, other.fail) end
        while not exists('done') do end";
    let errors = errors_without_memory(other, main);
    assert_eq!(errors, "");
}

/// Very many of them, until the list of `neoc` cannot grow. With 300 MB, Luau would have no memory before that.
#[cfg(target_os = "linux")]
#[test]
fn a_coroutine_can_get_more_turns_than_there_is_memory_for() {
    for add in ["task.defer(waits)", "task.delay(3600, waits)"] {
        let main = format!(
            "local waits = coroutine.create(function() while true do coroutine.yield() end end)
            local ok, problem = pcall(function() while true do {add} end end)
            assert(not ok and string.find(problem, 'not enough memory$'), problem)"
        );
        assert_eq!(errors_without_memory("return {}", &main), "", "{add}");
    }
}

/// Runs a script that has `task` and the functions of another module in `other`, with 200 MB of memory. It must reach its end, for which it needs no more memory.
#[cfg(target_os = "linux")]
fn errors_without_memory(other: &str, main: &str) -> String {
    use std::sync::{Mutex, PoisonError};

    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("other.luau"), other).unwrap();
    let main = format!(
        // How little is left at the end depends on the size of the program. It can be too little for a module.
        "local task, exit = require('@lute/task'), require('@lute/process').exit
        local other = require('@lute/vm').create('./other')
        {main}
        exit(3)"
    );
    fs::write(dir.path().join("main.luau"), main).unwrap();
    let mut shell = Command::new("bash");
    shell.env_remove("NEOC_ALLOW");
    shell.args([
        "-c",
        // No more memory than that, because several pipelines share one server. Without a deadline, a mistake would hold up all tests.
        "ulimit -v 200000; exec timeout 60 \"$0\" -A main.luau",
        env!("CARGO_BIN_EXE_neoc"),
    ]);
    let output = shell.current_dir(dir.path()).output().unwrap();
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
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

/// A file belongs to the VM that opened it. A handle cannot be copied. Lute 1.0.0 never ends here.
#[test]
fn a_file_handle_from_another_vm_is_no_other_file() {
    let dir = TempDir::new().unwrap();
    let writer = "local fs = require('@lute/fs')
        local log
        return {
            open = function() log = fs.open('log', 'w') end,
            write = function(file) fs.write(file, 'pears') end,
        }";
    fs::write(dir.path().join("writer.luau"), writer).unwrap();
    let main = "local writer = require('@lute/vm').create('./writer')
        writer.open()
        print(pcall(writer.write, require('@lute/fs').open('report', 'w')))";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    let (status, shown) = run(dir.path());
    assert_eq!(status, Some(0), "{shown}");
    assert_eq!(shown, "false\tFailed to copy arguments between VMs\n");
    assert_eq!(fs::read(dir.path().join("log")).unwrap(), b"");
}

/// It is more than fits into the pipe of stderr, and who reads that waits first for the end of a file that the script has left open.
#[cfg(target_os = "linux")]
#[test]
fn an_error_does_not_hold_up_what_its_reader_waits_for() {
    let dir = TempDir::new().unwrap();
    let pipe = dir.path().join("pipe");
    let made = Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let open = "KEPT = require('@lute/fs').open('pipe', 'w')";
    let fail = "error(string.rep('x', 200000), 0)";
    let child = format!(
        "require('@lute/task').delay(0.01, function() {open} {fail} end) return {{ ok = type }}"
    );
    fs::write(dir.path().join("child.luau"), child).unwrap();
    let exits = "return { exit = function() require('@lute/task').wait(0.3) require('@lute/process').exit(4) end }";
    fs::write(dir.path().join("exits.luau"), exits).unwrap();
    for (main, status, is_complete) in [
        (format!("{open} {fail}"), 1, true),
        (
            format!("{open} require('@lute/task').wait() {fail}"),
            0,
            true,
        ),
        // What runs for its end closes the file.
        (
            format!(
                "{open} coroutine.finally(coroutine.running(), function() require('@lute/fs').close(KEPT) end) {fail}"
            ),
            0,
            true,
        ),
        (
            format!("{open} require('@lute/task').defer(require('@lute/fs').close, KEPT) {fail}"),
            0,
            true,
        ),
        // Exiting closes it.
        (
            format!(
                "{open} require('@lute/task').defer(function() require('@lute/process').exit(3) end) {fail}"
            ),
            3,
            true,
        ),
        ("require('@lute/vm').create('./child')".to_owned(), 0, true),
        // These files only end with the process, so the error is cut.
        (
            format!(
                "KEPT = require('@rust/std').fs.File.create('pipe')
                require('@lute/task').defer(function() require('@lute/process').exit(4) end) {fail}"
            ),
            4,
            false,
        ),
        (
            format!(
                "{open} require('@lute/task').spawn(require('@lute/vm').create('./exits').exit) {fail}"
            ),
            4,
            false,
        ),
    ] {
        fs::write(dir.path().join("main.luau"), &main).unwrap();
        let mut neoc = neoc_with_deadline(dir.path());
        let neoc = neoc.stderr(std::process::Stdio::piped()).spawn().unwrap();
        let reader = Command::new("timeout")
            .args(["20", "cat"])
            .arg(&pipe)
            .output();
        assert!(reader.unwrap().status.success(), "{main}");
        let output = neoc.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(status), "{main}");
        assert!(!is_complete || output.stderr.len() > 200_000, "{main}");
    }
}

/// The parts that it reads are so small that `neoc` cannot write more for longer than `exit` waits.
#[cfg(target_os = "linux")]
#[test]
fn exit_waits_for_a_slow_reader_of_an_error() {
    use std::io::Read;

    let dir = TempDir::new().unwrap();
    let main = "require('@lute/task').defer(function() require('@lute/process').exit(3) end) error(string.rep('x', 200000), 0)";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    let mut neoc = neoc_with_deadline(dir.path());
    let mut neoc = neoc.stderr(std::process::Stdio::piped()).spawn().unwrap();
    let mut errors = neoc.stderr.take().unwrap();
    for _ in 0..12 {
        errors.read_exact(&mut [0; 256]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let mut rest = Vec::new();
    errors.read_to_end(&mut rest).unwrap();
    assert_eq!(neoc.wait().unwrap().code(), Some(3));
    assert!(rest.len() > 200_000 - 12 * 256, "{}", rest.len());
}

/// Who reads the errors can be waiting for the end of something that a package has open. So it is closed first, as the files are.
#[cfg(target_os = "linux")]
#[test]
fn exit_releases_what_a_package_has_open_before_it_waits_for_errors_to_be_read() {
    use std::io::{BufRead, BufReader, Read};

    let dir = TempDir::new().unwrap();
    example_library::write_package(
        &dir.path().join("sluice"),
        &example_library::build("sluice"),
        include_str!("../../neoc-module/examples/sluice.luau"),
        include_str!("../../neoc-module/examples/sluice-native.luau"),
    );
    let main = "local sluice = require('./sluice')
        -- A global, or it could be collected once the script has failed.
        KEPT = sluice.open()
        KEPT:write('water')
        sluice.report(KEPT:number())
        require('@lute/task').defer(function() require('@lute/process').exit(3) end)
        error(string.rep('x', 200000), 0)";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    let mut neoc = neoc_with_deadline(dir.path());
    neoc.stdout(std::process::Stdio::piped());
    let mut neoc = neoc.stderr(std::process::Stdio::piped()).spawn().unwrap();

    // Nothing reads the errors, which do not fit into their pipe, until the end of the gate has been seen.
    let mut printed = String::new();
    let mut stdout = BufReader::new(neoc.stdout.take().unwrap());
    stdout.read_line(&mut printed).unwrap();
    assert_eq!(printed, "drained: water\n");
    let mut errors = Vec::new();
    let mut stderr = neoc.stderr.take().unwrap();
    stderr.read_to_end(&mut errors).unwrap();
    assert_eq!(neoc.wait().unwrap().code(), Some(3));
    // All of it, so `neoc` had not given up on the reader when it closed the gate.
    assert!(errors.len() > 200_000, "{}", errors.len());
}
