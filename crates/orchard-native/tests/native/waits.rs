//! What becomes of the `async fn`s of `orchard` in the native module while their futures wait. The functions of `orchard::ripening`
//! count what their futures do, and most wait for a bell that a script rings, so nothing here depends on how fast it runs.

use std::{ffi::CString, fs, thread, time::Duration};

use luau_vm::{Everything, Limits, Vm};
use neoc_disk::{Disk, NativeOrigins, StartDirectory};
use tempfile::TempDir;

use super::folder_with_module;

/// Far longer than anything here takes. It only lets a test fail that would hang.
const DEADLINE: Duration = Duration::from_secs(60);

const TASK: luau_vm::Module = luau_vm::Module {
    name: c"@lute/task",
    functions: luau_vm::task_functions,
    refused: Vec::new,
    methods_of: None,
    modules: Vec::new,
};

const REQUESTS: luau_vm::Module = luau_vm::Module {
    name: c"@neoc/requests",
    functions: luau_vm::request_functions,
    refused: Vec::new,
    methods_of: None,
    modules: Vec::new,
};

/// A copy of the library of its own, and so with counters that no other test changes.
struct Orchard(TempDir);

impl Orchard {
    fn new() -> Self {
        let folder = folder_with_module();
        fs::write(folder.path().join("main.luau"), "").unwrap();
        Self(folder)
    }

    fn vm(&self, limits: Limits) -> Vm {
        let disk = Disk::new(StartDirectory::of_process(), NativeOrigins::default());
        let mut vm = Vm::new().unwrap();
        vm.add_require(disk, &[TASK, REQUESTS], Everything).unwrap();
        vm.limit(limits);
        vm
    }

    /// Runs a script that has the native module as `orchard`, its functions that wait as `ripening`, and `until_true`.
    fn run(&self, vm: &mut Vm, script: &str) -> Result<(), String> {
        let disk = Disk::new(StartDirectory::of_process(), NativeOrigins::default());
        let name = disk
            .name_of_script(&self.0.path().join("main.luau"))
            .unwrap();
        let name = CString::new([b"@", name.as_os_str().as_encoded_bytes()].concat()).unwrap();
        let script = format!(
            "local orchard = require('./orchard/native')
            local ripening = orchard.ripening
            local task = require('@lute/task')
            local requests = require('@neoc/requests')
            local function until_true(is_true)
                while not is_true() do task.wait(0.001) end
            end
            {script}"
        );
        vm.run(&name, script.as_bytes())
    }
}

/// With a time limit, so that a script that waits in vain fails.
fn limits() -> Limits {
    Limits {
        time: Some(DEADLINE),
        ..Limits::default()
    }
}

#[test]
fn other_tasks_go_on_while_calls_wait_in_one_runtime() {
    let orchard = Orchard::new();
    orchard
        .run(
            &mut orchard.vm(limits()),
            "local results, runtimes = {}, {}
            for n = 1, 20 do
                task.spawn(function()
                    table.insert(results, ripening.until_bell(1))
                end)
                task.spawn(function()
                    table.insert(runtimes, ripening.runtime())
                end)
            end
            -- All of them wait at once, and this task still runs to end their wait.
            until_true(function() return ripening.started() == 20 end)
            assert(ripening.finished() == 0 and #results == 0)
            ripening.ring()
            until_true(function() return #results == 20 and #runtimes == 20 end)
            for n = 1, 20 do
                assert(results[n] == 'rung' and runtimes[n] == runtimes[1], runtimes[n])
            end
            assert(ripening.runtime() == runtimes[1])
            assert(ripening.wait(10) == 'ripe')
            assert(ripening.finished() == 21 and ripening.dropped() == 21)",
        )
        .unwrap();
}

/// Has a request call `function` with a bell that does not ring, and stops it at its limit. Then runs `after`. Other tests can have the
/// computer for a while, so this tries again with a longer limit until the function has started before it.
fn stopped_request(function: &str, after: &str) {
    for seconds in [1, 5, 25] {
        let orchard = Orchard::new();
        let mut vm = orchard.vm(Limits {
            request: Some(Duration::from_secs(seconds)),
            ..limits()
        });
        let script = format!(
            "local is_stopped, has_result = false, false
            requests.spawn(function()
                ripening.{function}(1)
                has_result = true
            end, function()
                is_stopped = true
            end)
            until_true(function() return is_stopped end)
            if ripening.started() == 0 then error('not started') end
            {after}
            -- Another drop, or a result, would have come by now.
            task.wait(0.2)
            assert(ripening.dropped() == 1 and not has_result)"
        );
        match orchard.run(&mut vm, &script) {
            Err(error) if error.contains("not started") => {}
            result => return result.unwrap(),
        }
    }
    panic!("`{function}` never started before the limit");
}

#[test]
fn a_stopped_request_drops_its_future_once() {
    stopped_request(
        "until_bell",
        "until_true(function() return ripening.dropped() == 1 end)
        assert(ripening.finished() == 0)",
    );
}

#[test]
fn what_completes_after_nobody_waits_never_reaches_the_script() {
    // It blocks its thread, so it cannot be dropped, and completes when the bell rings.
    stopped_request(
        "deaf_until_bell",
        "assert(ripening.dropped() == 0)
        ripening.ring()
        until_true(function() return ripening.dropped() == 1 end)
        assert(ripening.finished() == 1)",
    );
}

#[test]
fn a_call_with_pairs_in_its_result_gives_each_value_or_drops_its_future() {
    let orchard = Orchard::new();
    orchard
        .run(
            &mut orchard.vm(limits()),
            "local results
            task.spawn(function()
                results = table.pack(ripening.counted_until_bell(1))
            end)
            until_true(function() return ripening.started() == 1 end)
            ripening.ring()
            until_true(function() return results ~= nil end)
            assert(results.n == 4)
            local word, rings, is_rung, bells = table.unpack(results)
            assert(word == 'rung' and rings == 1 and is_rung == true and bells == 1)",
        )
        .unwrap();
    stopped_request(
        "counted_until_bell",
        "until_true(function() return ripening.dropped() == 1 end)
        assert(ripening.finished() == 0)",
    );
}

/// Waits until the one future of this copy is gone, without having finished.
const DROPPED: &str = "until_true(function() return ripening.dropped() == 1 end)
    task.wait(0.2)
    assert(ripening.started() == 1 and ripening.finished() == 0 and ripening.dropped() == 1)";

#[test]
fn a_script_that_is_stopped_drops_its_future_and_its_vm_can_go() {
    let orchard = Orchard::new();
    let mut vm = orchard.vm(limits());
    let stop = vm.stop_handle();
    thread::scope(|threads| {
        threads.spawn(|| {
            let script = "until_true(function() return ripening.started() == 1 end)";
            let result = orchard.run(&mut orchard.vm(limits()), script);
            stop.stop();
            result.unwrap();
        });
        orchard.run(&mut vm, "ripening.until_bell(1)").unwrap_err();
    });
    // The call can still be pending here.
    drop(vm);
    orchard.run(&mut orchard.vm(limits()), DROPPED).unwrap();
}

#[test]
fn a_time_limit_drops_the_future() {
    for seconds in [1, 5, 25] {
        let orchard = Orchard::new();
        let mut vm = orchard.vm(Limits {
            time: Some(Duration::from_secs(seconds)),
            ..Limits::default()
        });
        let error = orchard.run(&mut vm, "ripening.until_bell(1)").unwrap_err();
        assert!(error.contains("longer than its limit"), "{error}");
        let mut next = orchard.vm(limits());
        let started = "if ripening.started() == 0 then error('not started') end";
        if orchard.run(&mut next, started).is_ok() {
            return orchard.run(&mut next, DROPPED).unwrap();
        }
    }
    panic!("the function never started before the limit");
}

#[test]
fn a_closed_coroutine_lets_its_call_finish() {
    let orchard = Orchard::new();
    orchard
        .run(
            &mut orchard.vm(limits()),
            "local has_result = false
            local running = coroutine.create(function()
                ripening.until_bell(1)
                has_result = true
            end)
            assert(coroutine.resume(running))
            until_true(function() return ripening.started() == 1 end)
            coroutine.close(running)
            -- Longer than it takes to see that nobody waits.
            task.wait(0.2)
            assert(ripening.dropped() == 0)
            ripening.ring()
            until_true(function() return ripening.dropped() == 1 end)
            assert(ripening.finished() == 1 and not has_result)",
        )
        .unwrap();
}
