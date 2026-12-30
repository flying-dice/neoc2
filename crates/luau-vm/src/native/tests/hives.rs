//! Futures that are not `Send`, which stay on the thread of their script across calls: the hives of `neoc-module`'s example `hive`.

use std::{
    sync::{
        Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use neoc_module::Libraries;

use super::shop::{Load, NOTES, run_in, vm_with};
use crate::{Limits, SharedThreads, Vm};

#[path = "../../../../neoc-module/examples/hive.rs"]
mod hive;

/// Far longer than anything here takes, so that a busy computer fails no test.
const DEADLINE: Duration = Duration::from_secs(60);

/// What the scripts have of `hive.luau`: they poll, and wait in between.
const JOINED: &str = "
    local task = require('@lute/task')
    local function finish(call)
        while true do
            local result = call:poll()
            if result then return result end
            native.wait(call:ticket())
        end
    end
    local function open(name) return finish(native.open(name)) end
";

/// The hives count for all of the process, so only one test at a time has some. It compares what it counts with what there was.
fn only_hives() -> MutexGuard<'static, ()> {
    static HIVES: Mutex<()> = Mutex::new(());
    HIVES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// With a time limit, so that a script that waits for something in vain fails.
fn vm() -> Vm {
    vm_within(Limits {
        time: Some(DEADLINE),
        ..Limits::default()
    })
}

fn vm_within(limits: Limits) -> Vm {
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    let libraries = *LIBRARIES.get_or_init(|| hive::module().into_libraries());
    let mut vm = vm_with(vec![("native", Load::V2(libraries.v2))]);
    vm.limit(limits);
    vm
}

fn run_joined(vm: &mut Vm, script: &str) -> Result<(), String> {
    run_in(vm, &format!("{JOINED}{script}"))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Counts {
    opened: u32,
    closed: u32,
    unfinished: u32,
}

impl Counts {
    /// What the module says now. It takes the notes, and also checks that no future has left its thread.
    fn now() -> Self {
        NOTES.take();
        let script =
            "note(`{native.opened()} {native.closed()} {native.unfinished()} {native.strays()}`)";
        run_in(&mut vm(), script).unwrap();
        let notes = NOTES.take();
        let counts: Vec<u32> = notes[0]
            .split(' ')
            .map(|count| count.parse().unwrap())
            .collect();
        assert_eq!(counts[3], 0, "a future has left its thread");
        Self {
            opened: counts[0],
            closed: counts[1],
            unfinished: counts[2],
        }
    }

    /// With this many more hives, all of them closed again, and this many more unfinished calls.
    fn after(self, hives: u32, unfinished: u32) -> Self {
        Self {
            opened: self.opened + hives,
            closed: self.closed + hives,
            unfinished: self.unfinished + unfinished,
        }
    }
}

/// How often the VMs of a test have come to `meet`.
static ARRIVED: AtomicU32 = AtomicU32::new(0);

/// Returns once there have been this many arrivals.
fn meet(arrivals: u32) {
    ARRIVED.fetch_add(1, Ordering::SeqCst);
    let start = Instant::now();
    while ARRIVED.load(Ordering::SeqCst) < arrivals {
        assert!(start.elapsed() < DEADLINE, "the other VM does not come");
        thread::yield_now();
    }
}

#[test]
fn two_threads_have_a_hive_1_each_at_the_same_time() {
    let _hives = only_hives();
    let before = Counts::now();
    ARRIVED.store(0, Ordering::SeqCst);
    // A new thread counts its hives from 1.
    let keeper = |name: &'static str| {
        thread::spawn(move || {
            let mut vm = vm();
            vm.offer(c"meet", meet).unwrap();
            let script = format!(
                "local hive = open('{name}')
                meet(2)
                note(finish(hive:gather(1)))
                note(finish(hive:gather(1)))
                meet(4)"
            );
            run_joined(&mut vm, &script).unwrap();
            NOTES.take()
        })
    };
    let keepers = ["clover", "heather"].map(|name| (name, keeper(name)));
    for (name, keeper) in keepers {
        let expected = [1, 2].map(|load| format!("{name} load {load} in hive 1"));
        assert_eq!(keeper.join().unwrap(), expected);
    }
    assert_eq!(Counts::now(), before.after(2, 0));
}

/// Has a VM of its own on this thread, which opens a hive and then closes it, or leaves that to the end of the VM.
fn in_another_vm(closes: bool) {
    let script = format!(
        "local hive = open('heather')
        note(finish(hive:gather(1)))
        if {closes} then finish(hive:close()) end"
    );
    run_joined(&mut vm(), &script).unwrap();
}

#[test]
fn a_vm_leaves_the_hives_of_another_on_its_thread() {
    let _hives = only_hives();
    let before = Counts::now();
    let notes = thread::spawn(|| {
        let mut vm = vm();
        vm.offer(c"in_another_vm", in_another_vm).unwrap();
        run_joined(
            &mut vm,
            "local hive = open('clover')
            note(finish(hive:gather(1)))
            in_another_vm(true)
            note(finish(hive:gather(1)))
            in_another_vm(false)
            note(finish(hive:gather(1)))",
        )
        .unwrap();
        NOTES.take()
    });
    assert_eq!(
        notes.join().unwrap(),
        [
            "clover load 1 in hive 1",
            "heather load 1 in hive 2",
            "clover load 2 in hive 1",
            "heather load 1 in hive 3",
            "clover load 3 in hive 1",
        ]
    );
    assert_eq!(Counts::now(), before.after(3, 0));
}

#[test]
fn a_canceled_call_drops_its_future_at_once() {
    let _hives = only_hives();
    let before = Counts::now();
    let mut vm = vm();
    run_joined(
        &mut vm,
        r#"
        local opened, closed, unfinished = native.opened(), native.closed(), native.unfinished()
        local function counts(more_opened, more_closed, more_unfinished)
            assert(native.opened() == opened + more_opened, native.opened() - opened)
            assert(native.closed() == closed + more_closed, native.closed() - closed)
            assert(native.unfinished() == unfinished + more_unfinished, native.unfinished() - unfinished)
        end
        -- Before its first poll, a future has not even started.
        native.open('never'):cancel()
        counts(0, 0, 1)
        -- After that, the hive is there, and goes with the future.
        local opening = native.open('brief')
        local ticket = opening:ticket()
        assert(opening:poll() == nil)
        counts(1, 0, 1)
        opening:cancel()
        counts(1, 1, 2)
        assert(native.wait(ticket) and native.wait('made up'))
        local ok, problem = pcall(function() opening:poll() end)
        assert(not ok and string.find(tostring(problem), "'cancel' took it"), tostring(problem))

        local hive = open('clover')
        local gathering = hive:gather(100000)
        assert(gathering:poll() == nil)
        gathering:cancel()
        counts(2, 1, 3)
        local done = hive:gather(0)
        finish(done)
        local _, problem = pcall(done.poll, done)
        assert(problem.code == 'over', tostring(problem))
        -- A closing that nobody polls closes the hive too.
        hive:close():cancel()
        counts(2, 2, 4)
        "#,
    )
    .unwrap();
    drop(vm);
    assert_eq!(Counts::now(), before.after(2, 4));
}

#[test]
fn a_closed_or_collected_hive_wakes_its_gatherings() {
    let _hives = only_hives();
    let before = Counts::now();
    let mut vm = vm();
    run_joined(
        &mut vm,
        r#"
        local function gone(gathering)
            local _, problem = pcall(finish, gathering)
            assert(problem.code == 'gone', tostring(problem))
        end
        local hive = open('clover')
        local one, other = hive:gather(100000), hive:gather(100000)
        assert(one:poll() == nil and other:poll() == nil)
        finish(hive:close())
        -- The close has woken both, so neither wait takes its whole round.
        assert(native.wait(one:ticket()) and native.wait(other:ticket()))
        gone(one)
        gone(other)
        local ok, problem = pcall(function() hive:gather(1) end)
        assert(not ok and string.find(tostring(problem), "'close' took it"), tostring(problem))

        -- While a task waits.
        local hive = open('clover')
        local is_over = false
        task.spawn(function()
            gone(hive:gather(100000))
            is_over = true
        end)
        task.wait(0.02)
        finish(hive:close())
        while not is_over do task.wait(0.01) end

        -- Nobody holds the hive, so the collector takes it.
        local closed = native.closed()
        local gathering = open('clover'):gather(100000)
        gathering:poll()
        while native.closed() == closed do
            table.create(100)
            task.wait()
        end
        assert(native.wait(gathering:ticket()))
        gone(gathering)

        local hive = open('clover')
        local gatherings = {}
        for n = 1, 16 do gatherings[n] = hive:gather(100000) end
        local ok, problem = pcall(function() hive:gather(1) end)
        assert(not ok and problem.code == 'full', tostring(problem))
        -- One that is canceled or done makes room.
        gatherings[1]:cancel()
        finish(hive:gather(0))
        finish(hive:gather(0))
        "#,
    )
    .unwrap();
    drop(vm);
    let after = Counts::now();
    assert_eq!(
        (after.opened, after.closed),
        (before.opened + 4, before.closed + 4)
    );
}

#[test]
fn a_request_that_is_stopped_while_it_waits_leaves_nothing_behind() {
    let _hives = only_hives();
    let before = Counts::now();
    let mut vm = vm_within(Limits {
        time: Some(DEADLINE),
        request: Some(Duration::from_secs(1)),
        ..Limits::default()
    });
    run_joined(
        &mut vm,
        r#"
        local requests = require('@neoc/requests')
        local hive = open('clover')
        local is_stopped = false
        requests.spawn(function()
            finish(hive:gather(100000))
            note('after the wait')
        end, function()
            is_stopped = true
            note('stopped')
        end)
        while not is_stopped do task.wait(0.01) end
        -- The hive is as usable as before.
        note(string.match(finish(hive:gather(1)), '^clover load 1 '))
        "#,
    )
    .unwrap();
    assert_eq!(NOTES.take(), ["stopped", "clover load 1 "]);
    drop(vm);
    assert_eq!(Counts::now(), before.after(1, 1));
}

#[test]
fn a_script_that_is_stopped_while_it_waits_frees_its_hive_and_its_waiting_thread() {
    let _hives = only_hives();
    let before = Counts::now();
    // With one thread for both, the second VM gets its turn only once the wait of the first has returned.
    let threads = SharedThreads::new(1);
    let mut stopped = vm_within(Limits {
        time: Some(Duration::from_secs(1)),
        ..Limits::default()
    });
    stopped.share_threads(threads.clone());
    let error = run_joined(
        &mut stopped,
        "local hive = open('clover')
        note('waits')
        finish(hive:gather(100000))",
    )
    .unwrap_err();
    assert!(error.contains("longer than its limit of 1s"), "{error}");
    assert_eq!(NOTES.take(), ["waits"]);
    drop(stopped);
    let mut next = vm();
    next.share_threads(threads);
    run_in(&mut next, "assert(native.wait('none'))").unwrap();
    assert_eq!(Counts::now(), before.after(1, 1));
}

#[test]
fn the_end_of_a_vm_closes_the_hives_of_its_pending_calls_at_once() {
    let _hives = only_hives();
    let before = Counts::now();
    let mut vm = vm();
    run_joined(
        &mut vm,
        r#"
        local polled = native.open('opening')
        polled:poll()
        local unpolled = native.open('never')
        local hive = open('gathering')
        local gatherings = { hive:gather(100000), hive:gather(100000) }
        gatherings[1]:poll()
        local closing = open('closing'):close()
        closing:poll()
        local other = open('never closing'):close()
        keep = { polled, unpolled, hive, gatherings, closing, other }
        "#,
    )
    .unwrap();
    drop(vm);
    // `opening`, `gathering`, `closing` and `never closing`, and six calls without a result.
    assert_eq!(Counts::now(), before.after(4, 6));
}

#[test]
fn each_hive_is_closed_once_whatever_its_calls_do() {
    let _hives = only_hives();
    let before = Counts::now();
    let mut vm = vm();
    run_joined(
        &mut vm,
        r#"
        local stages = {
            function(hive) finish(hive:close()) end,
            function(hive) hive:close():poll() end,
            function(hive) hive:close() end,
            function(hive) hive:gather(100000):poll() finish(hive:close()) end,
            function(hive) finish(hive:gather(0)) finish(hive:close()) end,
            function(hive) hive:gather(100000):poll() end,
            function(hive) hive:gather(100000) end,
            function(hive) local closing = hive:close() closing:poll() closing:cancel() end,
            function(hive)
                local gathering = hive:gather(100000)
                gathering:poll()
                gathering:cancel()
            end,
        }
        local before = native.closed()
        for _ = 1, 10 do
            for _, stage in stages do
                stage(open('clover'))
            end
        end
        -- The forgotten ones are for the collector.
        while native.closed() < before + 10 * #stages do
            table.create(100)
            task.wait()
        end
        "#,
    )
    .unwrap();
    drop(vm);
    let after = Counts::now();
    assert_eq!(
        (after.opened, after.closed),
        (before.opened + 90, before.closed + 90)
    );
}

#[test]
fn other_tasks_have_their_turns_during_a_wait() {
    let _hives = only_hives();
    run_joined(
        &mut vm(),
        r#"
        local hive = open('clover')
        local turns, is_over = 0, false
        task.spawn(function()
            while not is_over do
                turns += 1
                task.wait()
            end
        end)
        local before = turns
        finish(hive:gather(20))
        is_over = true
        assert(turns > before, turns)
        "#,
    )
    .unwrap();
}

#[test]
fn a_wake_that_comes_before_the_wait_is_not_lost() {
    let _hives = only_hives();
    run_joined(
        &mut vm(),
        r#"
        local hive = open('clover')
        -- A lost wake would leave `wait` to return `false` at the end of its round.
        for _ = 1, 500 do
            local gathering = hive:gather(0)
            while not gathering:poll() do
                assert(native.wait(gathering:ticket()), 'a wake was lost')
            end
        end
        -- With the wake surely first.
        for _ = 1, 10 do
            local gathering = hive:gather(1)
            assert(gathering:poll() == nil)
            task.wait(0.03)
            assert(native.wait(gathering:ticket()), 'a wake was lost')
            assert(gathering:poll())
        end
        "#,
    )
    .unwrap();
}
