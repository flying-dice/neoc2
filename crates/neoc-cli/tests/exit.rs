//! A worker can end the program while the script, or another worker, is held up by anything. The questions at a terminal are in `terminal.rs`.

use std::{
    fs,
    process::Command,
    time::{Duration, Instant},
};

use tempfile::TempDir;

const FILES: [(&str, &str); 4] = [
    (
        "exits",
        "local task, process = require('@lute/task'), require('@lute/process')
        return { exit_after = function(seconds) task.wait(seconds) process.exit(3) end }",
    ),
    (
        "waits",
        "local task, vm = require('@lute/task'), require('@lute/vm')
        return {
            wait = function() task.wait(60) end,
            spin = function() while true do pcall(error) end end,
            create = function(path) vm.create(path) end,
        }",
    ),
    ("loads_forever", "while true do end"),
    (
        "starts_itself",
        "require('@lute/vm').create('./starts_itself')",
    ),
];

#[test]
fn whatever_holds_up_a_script_does_not_hold_up_an_exit() {
    let dir = TempDir::new().unwrap();
    for (name, source) in FILES {
        fs::write(dir.path().join(name).with_extension("luau"), source).unwrap();
    }
    for source in [
        "task.wait(60)",
        "vm.create('./waits').wait()",
        "vm.create('./waits').spin()",
        "vm.create('./loads_forever')",
        "vm.create('./waits').create('./loads_forever')",
        // Room for one more worker.
        "while true do pcall(function() vm.create('./starts_itself') end) end",
        "while true do pcall(error) end",
        "coroutine.finally(coroutine.running(), function() while true do end end)",
        "coroutine.finally(coroutine.running(), function() while true do end end) error('own')",
    ] {
        let script = format!(
            "local task, vm = require('@lute/task'), require('@lute/vm')
            local exits = vm.create('./exits')
            print('started')
            task.spawn(exits.exit_after, 0.3)
            {source}"
        );
        fs::write(dir.path().join("main.luau"), script).unwrap();
        let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
        neoc.args(["-A", "main.luau"]).current_dir(&dir);
        neoc.env_remove("NEOC_ALLOW");
        let start = Instant::now();
        let output = neoc.output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(3), "{source}: {stderr}");
        // Not even that the script had to end.
        assert_eq!(stderr, "", "{source}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(stdout.trim_end(), "started", "{source}");
        assert!(start.elapsed() < Duration::from_secs(4), "{source}");
    }
}

/// It searches a long text for another one, which nothing can stop. The end waits 5 seconds for that, and then leaves it behind.
#[test]
fn a_script_with_a_worker_that_nothing_can_stop_ends_with_its_own_error() {
    let dir = TempDir::new().unwrap();
    let searches = "return { search = function()
            local part = string.rep('a', 2000000)
            string.find(string.rep('a', 5000000) .. 'b', part .. 'b' .. part, 1, true)
            string.find(string.rep(part, 3), part .. 'b', 1, true)
        end }";
    fs::write(dir.path().join("searches.luau"), searches).unwrap();
    let main = "local task = require('@lute/task')
        task.spawn(require('@lute/vm').create('./searches').search)
        task.wait(0.5)
        print('shown')
        error('own')";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.args(["-A", "main.luau"]).current_dir(&dir);
    neoc.env_remove("NEOC_ALLOW");
    let output = neoc.output().unwrap();
    let shown = |bytes| String::from_utf8_lossy(bytes).trim_end().to_owned();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(shown(&output.stdout), "shown");
    assert_eq!(shown(&output.stderr), "main.luau:5: own");
}
