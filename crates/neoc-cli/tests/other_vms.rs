//! Scripts with other VMs, for what `requirements/features/020-run-a-module-in-another-vm.feature` leaves out. The example `nursery` of `neoc-module`
//! gives them those and tasks.

mod example_library;

use std::{fs, path::Path, process::Command};

use tempfile::TempDir;

/// A folder with these packages.
fn folder_with(packages: &[&str]) -> TempDir {
    let dir = TempDir::new().unwrap();
    for package in packages {
        example_library::write_package(&dir.path().join(package), package);
    }
    dir
}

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
    let dir = folder_with(&["nursery"]);
    let busy = "return { work = function() while true do pcall(error) end end }";
    fs::write(dir.path().join("busy.luau"), busy).unwrap();
    let main = "local nursery = require('./nursery')
        for _ = 1, 4 do nursery.spawn(nursery.create_vm('./busy').work) end
        print('closed')
        require('@rust/std').process.exit(3)";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    for _ in 0..20 {
        assert_eq!(run(dir.path()), (Some(3), "closed\n".to_owned()));
    }
}

/// Each reads from a pipe until nobody holds its other end, which is for another VM: a sibling, one of its own, or the one that has created it, with a file
/// of Rust or what a package has open.
#[cfg(target_os = "linux")]
#[test]
fn vms_that_wait_for_each_other_do_not_hold_up_the_end() {
    use std::io::{BufRead, BufReader, Read};

    let dir = folder_with(&["nursery", "sluice"]);
    let path = dir.path();
    let made = Command::new("mkfifo").arg(path.join("pipe")).status();
    assert!(made.unwrap().success());
    let pipe = "local std, nursery = require('@rust/std'), require('./nursery')
        return {
            read_later = function() nursery.defer(function() std.fs.read('pipe') end) end,
            drain_later = function(gate)
                nursery.defer(require('./sluice').drain, gate)
                -- Its turn comes once `drain` has claimed the reader.
                nursery.defer(function() std.fs.write('held', 'yes') end)
            end,
            hold = function()
                local pipe = std.fs.File.create('pipe')
                std.fs.write('held', 'yes')
                while not std.fs.exists('told') do nursery.wait(0.01) end
                std.mem.drop(pipe)
            end,
            read_from_own = function() nursery.spawn(nursery.create_vm('./pipe').hold) std.fs.read('pipe') end,
        }";
    fs::write(path.join("pipe.luau"), pipe).unwrap();
    let sibling_writer = "create('./pipe').read_later() nursery.spawn(create('./pipe').hold)";
    let own_child_writer = "nursery.spawn(create('./pipe').read_from_own)";
    let creator_with_file = "create('./pipe').read_later()
        KEPT = std.fs.File.create('pipe') std.fs.write('held', 'yes')";
    let creator_with_package = "KEPT = require('./sluice').open()
        create('./pipe').drain_later(KEPT:number())";
    // An error is only for the status if nothing else is left to do.
    for (start, status) in [
        (sibling_writer, 0),
        (own_child_writer, 0),
        (creator_with_file, 1),
        (creator_with_package, 1),
    ] {
        let main = format!(
            "local std, nursery = require('@rust/std'), require('./nursery')
            local create = nursery.create_vm
            {start}
            while not std.fs.exists('held') do nursery.wait(0.01) end
            nursery.wait(0.1)
            std.fs.remove_file('held')
            -- An error in the turn right after a timer is not for the status.
            nursery.yield()
            error('own', 0)"
        );
        fs::write(path.join("main.luau"), main).unwrap();
        let mut neoc = neoc_with_deadline(path);
        let mut neoc = neoc.stderr(std::process::Stdio::piped()).spawn().unwrap();
        let mut stderr = BufReader::new(neoc.stderr.take().unwrap());
        let mut shown = String::new();
        stderr.read_line(&mut shown).unwrap();
        // Only now can `hold` end, so it was still left to do when the script failed.
        let told = path.join("told");
        fs::write(&told, "").unwrap();
        stderr.read_to_string(&mut shown).unwrap();
        let ended = neoc.wait().unwrap();
        fs::remove_file(told).unwrap();
        assert_eq!(
            (ended.code(), shown.lines().next()),
            (Some(status), Some("own")),
            "{start}"
        );
        // Nothing failed in another VM.
        assert_eq!(shown.matches("stacktrace:").count(), 1, "{shown}");
    }
}

/// Those calls still run, so their arguments are kept. All of them would need 640 MB, so some calls fail. The tables are small enough to fail at any step.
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
    let other = "local write = require('@rust/std').fs.write
        local count = 0
        return {
            fail = function()
                count += 1
                if count == 80 then write('done', '') end
                error(string.rep('x', 8 * 1024 * 1024), 0)
            end,
        }";
    let main = "local exists = require('@rust/std').fs.exists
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

/// Runs a script that has `nursery` as `task` and the functions of another module in `other`, with 200 MB of memory. It must reach its end, for which it needs no more memory.
#[cfg(target_os = "linux")]
fn errors_without_memory(other: &str, main: &str) -> String {
    use std::sync::{Mutex, PoisonError};

    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = folder_with(&["nursery"]);
    fs::write(dir.path().join("other.luau"), other).unwrap();
    let main = format!(
        // How little is left at the end depends on the size of the program. It can be too little for a module.
        "local task, exit = require('./nursery'), require('@rust/std').process.exit
        local other = task.create_vm('./other')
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
    let dir = folder_with(&["nursery"]);
    fs::write(
        dir.path().join("pears.luau"),
        "return { count = function() return 3 end }",
    )
    .unwrap();
    let main = "local nursery = require('./nursery')
        require('@rust/std').env.set_current_dir('/')
        print(nursery.create_vm('./pears').count())";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    assert_eq!(run(dir.path()), (Some(0), "3\n".to_owned()));
}

/// A file belongs to the VM that opened it, and cannot be copied to another one.
#[test]
fn a_file_from_another_vm_is_no_other_file() {
    let dir = folder_with(&["nursery"]);
    let writer = "local File = require('@rust/std').fs.File
        local log
        return {
            open = function() log = File.create('log') end,
            grow = function(file) file:set_len(5) end,
        }";
    fs::write(dir.path().join("writer.luau"), writer).unwrap();
    let main = "local writer = require('./nursery').create_vm('./writer')
        writer.open()
        print(pcall(writer.grow, require('@rust/std').fs.File.create('report')))";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    let (status, shown) = run(dir.path());
    assert_eq!(status, Some(0), "{shown}");
    assert_eq!(shown, "false\tFailed to copy arguments between VMs\n");
    for file in ["log", "report"] {
        assert_eq!(fs::read(dir.path().join(file)).unwrap(), b"", "{file}");
    }
}

/// It is more than fits into the pipe of stderr, and who reads that waits first for the end of a file that the script has left open.
#[cfg(target_os = "linux")]
#[test]
fn an_error_does_not_hold_up_what_its_reader_waits_for() {
    let dir = folder_with(&["nursery"]);
    let pipe = dir.path().join("pipe");
    let made = Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let open = "KEPT = require('@rust/std').fs.File.create('pipe')";
    let fail = "error(string.rep('x', 200000), 0)";
    let child = format!(
        "require('./nursery').delay(0.01, function() {open} {fail} end) return {{ ok = type }}"
    );
    fs::write(dir.path().join("child.luau"), child).unwrap();
    let exits = "return { exit = function() require('./nursery').wait(0.3) require('@rust/std').process.exit(4) end }";
    fs::write(dir.path().join("exits.luau"), exits).unwrap();
    for (main, status, is_complete) in [
        (format!("{open} {fail}"), 1, true),
        (
            format!("{open} require('./nursery').wait() {fail}"),
            0,
            true,
        ),
        // What runs for its end closes the file.
        (
            format!(
                "{open} coroutine.finally(coroutine.running(), function() require('@rust/std').mem.drop(KEPT) end) {fail}"
            ),
            0,
            true,
        ),
        (
            format!(
                "{open} require('./nursery').defer(require('@rust/std').mem.drop, KEPT) {fail}"
            ),
            0,
            true,
        ),
        (
            "require('./nursery').create_vm('./child')".to_owned(),
            0,
            true,
        ),
        // These files only end with the process, so the error is cut.
        (
            format!(
                "{open} require('./nursery').defer(function() require('@rust/std').process.exit(4) end) {fail}"
            ),
            4,
            false,
        ),
        (
            format!(
                "{open} local nursery = require('./nursery') nursery.spawn(nursery.create_vm('./exits').exit) {fail}"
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

    let dir = folder_with(&["nursery"]);
    let main = "require('./nursery').defer(function() require('@rust/std').process.exit(3) end) error(string.rep('x', 200000), 0)";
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

/// Who reads the errors can be waiting for the end of something that a package has open. So it is closed first, whether Rust's `exit` or that of
/// a package ends the program.
#[cfg(target_os = "linux")]
#[test]
fn exit_releases_what_a_package_has_open_before_it_waits_for_errors_to_be_read() {
    use std::io::{BufRead, BufReader, Read};

    let dir = folder_with(&["ledger", "nursery", "sluice"]);
    for exit in [
        "require('@rust/std').process.exit",
        "require('./ledger').exit",
    ] {
        let main = format!(
            "local sluice = require('./sluice')
            -- A global, or it could be collected once the script has failed.
            KEPT = sluice.open()
            KEPT:write('water')
            sluice.report(KEPT:number())
            require('./nursery').defer(function() {exit}(3) end)
            error(string.rep('x', 200000), 0)"
        );
        fs::write(dir.path().join("main.luau"), main).unwrap();
        let mut neoc = neoc_with_deadline(dir.path());
        neoc.stdout(std::process::Stdio::piped());
        let mut neoc = neoc.stderr(std::process::Stdio::piped()).spawn().unwrap();

        // Nothing reads the errors, which do not fit into their pipe, until the end of the gate has been seen.
        let mut printed = String::new();
        let mut stdout = BufReader::new(neoc.stdout.take().unwrap());
        stdout.read_line(&mut printed).unwrap();
        assert_eq!(printed, "drained: water\n", "{exit}");
        let mut errors = Vec::new();
        let mut stderr = neoc.stderr.take().unwrap();
        stderr.read_to_end(&mut errors).unwrap();
        assert_eq!(neoc.wait().unwrap().code(), Some(3), "{exit}");
        // All of it, so `neoc` had not given up on the reader when it closed the gate.
        assert!(errors.len() > 200_000, "{exit}: {}", errors.len());
    }
}
