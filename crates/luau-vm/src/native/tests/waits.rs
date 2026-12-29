//! Something that stays open in a library while scripts wait for it: the ovens of `neoc-module`'s example `oven`.

use std::{
    sync::{Mutex, MutexGuard, OnceLock, PoisonError},
    thread,
    time::{Duration, Instant},
};

use neoc_module::Libraries;

use super::shop::{Load, NOTES, run_in, vm_with};
use crate::{Limits, SharedThreads, Vm};

#[path = "../../../../neoc-module/examples/oven.rs"]
mod oven;

/// Far longer than anything here takes, so that a busy computer fails no test.
const DEADLINE: Duration = Duration::from_secs(60);

/// The ovens count for all of the process, so only one test at a time has some. It compares what it counts with what there was.
fn only_ovens() -> MutexGuard<'static, ()> {
    static OVENS: Mutex<()> = Mutex::new(());
    OVENS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn vm() -> Vm {
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    let libraries = *LIBRARIES.get_or_init(|| oven::module().into_libraries());
    vm_with(vec![("native", Load::V2(libraries.v2))])
}

/// What `closed` and `baked` of the module say now. It takes the notes.
fn counts() -> (u32, u32) {
    NOTES.take();
    run_in(&mut vm(), "note(`{native.closed()} {native.baked()}`)").unwrap();
    let notes = NOTES.take();
    let (closed, baked) = notes[0].split_once(' ').expect("two numbers");
    (closed.parse().unwrap(), baked.parse().unwrap())
}

/// The runtime of the ovens drops what was aborted when it gets to it.
fn wait_until_closed(expected: u32) {
    let start = Instant::now();
    while counts().0 != expected {
        assert!(start.elapsed() < DEADLINE, "{} of {expected}", counts().0);
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_request_that_is_stopped_while_it_waits_does_not_stop_the_operation() {
    let _ovens = only_ovens();
    let (closed, baked) = counts();
    let mut vm = vm();
    vm.limit(Limits {
        request: Some(Duration::from_secs(1)),
        ..Limits::default()
    });
    // The loaf takes 4 seconds, so it is not there yet when the request is stopped.
    run_in(
        &mut vm,
        r#"
        local task = require('@lute/task')
        local requests = require('@neoc/requests')
        local oven = native.open()
        local before, closed, turns, is_stopped = native.baked(), native.closed(), 0, false
        requests.spawn(function()
            local ticket = oven:start('pear', 400, 100000)
            repeat until native.wait(ticket)
            note('after the wait')
        end, function()
            is_stopped = true
            note(`stopped, {native.baked() - before} baked`)
        end)
        task.spawn(function()
            while not is_stopped do
                turns += 1
                task.wait(0.01)
            end
        end)
        while native.baked() == before do task.wait(0.01) end
        note(`turns meanwhile: {turns > 5}`)
        assert(native.closed() == closed)
        -- The request that was stopped has not taken the oven with it.
        local ticket = oven:start('plum', 1, 100000)
        local loaf
        repeat loaf = native.wait(ticket) until loaf
        note(loaf)
        "#,
    )
    .unwrap();
    assert_eq!(
        NOTES.take(),
        ["stopped, 0 baked", "turns meanwhile: true", "plum loaf 2"]
    );
    assert_eq!(counts(), (closed, baked + 2));
    drop(vm);
    wait_until_closed(closed + 1);
}

#[test]
fn a_script_that_is_stopped_while_it_waits_frees_the_oven_and_its_waiting_thread() {
    let _ovens = only_ovens();
    let (closed, baked) = counts();
    // With one thread for both, the second VM gets its turn only once the wait of the first has returned.
    let threads = SharedThreads::new(1);
    let mut stopped = vm();
    stopped.share_threads(threads.clone());
    stopped.limit(Limits {
        time: Some(Duration::from_secs(1)),
        ..Limits::default()
    });
    let error = run_in(
        &mut stopped,
        r#"
        local oven = native.open()
        local ticket = oven:start('plum', 100000, 1000000)
        note('waits')
        repeat until native.wait(ticket)
        "#,
    )
    .unwrap_err();
    assert!(error.contains("longer than its limit of 1s"), "{error}");
    assert_eq!(NOTES.take(), ["waits"]);
    drop(stopped);
    let mut next = vm();
    next.share_threads(threads);
    next.limit(Limits {
        time: Some(DEADLINE),
        ..Limits::default()
    });
    run_in(
        &mut next,
        "local _, problem = pcall(native.wait, 'none') assert(problem.code == 'gone')",
    )
    .unwrap();
    wait_until_closed(closed + 1);
    assert_eq!(counts(), (closed + 1, baked));
}

#[test]
fn each_oven_is_closed_once_whatever_its_operations_do() {
    let _ovens = only_ovens();
    let (closed, _) = counts();
    let mut vm = vm();
    run_in(
        &mut vm,
        r#"
        local task = require('@lute/task')
        local function wait(ticket)
            local loaf
            repeat loaf = native.wait(ticket) until loaf
            return loaf
        end
        local function fails_with(code, ticket)
            local ok, problem = pcall(wait, ticket)
            assert(not ok and problem.code == code, tostring(problem))
        end
        local stages = {
            function(oven) oven:close() end,
            function(oven) oven:start('pear', 100000, 1000000) oven:close() end,
            function(oven) oven:start('pear', 100000, 1000000) task.wait(0.02) oven:close() end,
            function(oven) wait(oven:start('pear', 1, 10000)) oven:close() end,
            function(oven) oven:start('pear', 1, 10000) task.wait(0.03) oven:close() end,
            function(oven) oven:start('pear', 100000, 1000000) end,
            function(oven) oven:start('pear', 1, 10000) end,
            function(oven)
                local ticket = oven:start('pear', 100000, 1000000)
                assert(native.cancel(ticket))
                fails_with('canceled', ticket)
            end,
            function(oven) fails_with('too_long', oven:start('pear', 100000, 1)) end,
            -- Closed or forgotten while a task waits: that one gets an end too.
            function(oven)
                local ticket = oven:start('pear', 100000, 1000000)
                local is_over = false
                task.spawn(function()
                    fails_with('gone', ticket)
                    is_over = true
                end)
                task.wait(0.02)
                oven:close()
                while not is_over do task.wait(0.01) end
            end,
        }
        local before = native.closed()
        for _ = 1, 10 do
            for _, stage in stages do
                stage(native.open())
            end
        end
        -- The forgotten ones are for the collector.
        while native.closed() < before + 10 * #stages do
            table.create(100)
            task.wait()
        end
        native.open():start('pear', 100000, 1000000)
        native.open()
        "#,
    )
    .unwrap();
    drop(vm);
    // Ten rounds of ten stages, and two that the end of the VM closes.
    wait_until_closed(closed + 102);
}

#[test]
fn only_one_wait_gets_a_result() {
    let _ovens = only_ovens();
    let (closed, _) = counts();
    let mut vm = vm();
    run_in(
        &mut vm,
        r#"
        local task = require('@lute/task')
        local oven = native.open()
        local ticket = oven:start('pear', 20, 10000)
        local loaves, refused = {}, {}
        local function wait()
            local ok, result
            repeat ok, result = pcall(native.wait, ticket) until not ok or result
            table.insert(if ok then loaves else refused, if ok then result else result.code)
        end
        task.spawn(wait)
        task.spawn(wait)
        while #loaves + #refused < 2 do task.wait(0.01) end
        assert(table.concat(loaves) == 'pear loaf 1' and table.concat(refused) == 'gone')
        for _, unknown in { ticket, 'made up' } do
            local _, problem = pcall(native.wait, unknown)
            assert(problem.code == 'gone', tostring(problem))
            assert(not native.cancel(unknown))
        end

        local tickets = {}
        for n = 1, 16 do tickets[n] = oven:start('pear', 100000, 1000000) end
        local _, problem = pcall(oven.start, oven, 'pear', 1, 10000)
        assert(problem.code == 'full', tostring(problem))
        -- A canceled one makes room once its result is fetched.
        assert(native.cancel(tickets[1]))
        assert(not pcall(native.wait, tickets[1]))
        while not pcall(oven.start, oven, 'pear', 1, 10000) do task.wait(0.01) end
        oven:close()
        "#,
    )
    .unwrap();
    drop(vm);
    wait_until_closed(closed + 1);
}
