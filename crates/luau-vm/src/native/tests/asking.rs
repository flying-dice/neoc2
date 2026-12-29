//! Functions that can ask whether anybody still waits for their result, with [`flag::CAN_ASK`].

use std::{
    sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

use neoc_module::{
    Libraries, Module, Waiting,
    interface::{flag, kind},
};

use super::{
    KEEPS_THREADS,
    shop::{Load, NOTES, Shape, run_in, vm_with},
};
use crate::{Limits, StopHandle, Vm};

/// Far longer than anything here takes. It only lets a test fail that would hang.
const DEADLINE: Duration = Duration::from_secs(60);

/// How far the function of one test is, and what the test lets it do.
struct Probe {
    reached: Mutex<u8>,
    changed: Condvar,
}

const STARTED: u8 = 1;
/// The function can go on.
const RELEASED: u8 = 2;
/// It has heard that nobody waits.
const HEARD: u8 = 4;

impl Probe {
    const fn new() -> Self {
        Self {
            reached: Mutex::new(0),
            changed: Condvar::new(),
        }
    }

    fn reached(&self) -> MutexGuard<'_, u8> {
        self.reached.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn reach(&self, step: u8) {
        *self.reached() |= step;
        self.changed.notify_all();
    }

    fn has(&self, step: u8) -> bool {
        *self.reached() & step != 0
    }

    /// Whether the step was reached before the deadline.
    fn wait_for(&self, step: u8) -> bool {
        let waited = (self.changed)
            .wait_timeout_while(self.reached(), DEADLINE, |reached| *reached & step == 0);
        !waited.unwrap_or_else(PoisonError::into_inner).1.timed_out()
    }
}

/// Each test has its own, because they run at the same time.
static PROBES: [Probe; 8] = [const { Probe::new() }; 8];

const AT_REQUEST_LIMIT: usize = 0;
const AT_TIME_LIMIT: usize = 1;
const AT_HOST_STOP: usize = 2;
const AT_VM_DROP: usize = 3;
const CLOSED: usize = 4;
const STOPPED_VM: usize = 5;
const OTHER_VM: usize = 6;
const ON_ITS_OWN_THREAD: usize = 7;

/// Asks until nobody waits.
fn ask_until_over(probe: &Probe, waiting: &Waiting) {
    probe.reach(STARTED);
    let start = Instant::now();
    while !waiting.is_over() {
        if start.elapsed() > DEADLINE {
            return;
        }
        thread::sleep(Duration::from_millis(1));
    }
    // It never goes back.
    if waiting.is_over() {
        probe.reach(HEARD);
    }
}

fn follow<const TEST: usize>(waiting: &Waiting) {
    ask_until_over(&PROBES[TEST], waiting);
}

/// As [`follow`], on a thread that the function has started.
fn follow_elsewhere(waiting: &Waiting) {
    thread::scope(|threads| {
        threads.spawn(|| ask_until_over(&PROBES[ON_ITS_OWN_THREAD], waiting));
    });
}

/// Asks for the first time once the test lets it, and returns what it heard.
fn hold<const TEST: usize>(waiting: &Waiting) -> bool {
    let probe = &PROBES[TEST];
    probe.reach(STARTED);
    probe.wait_for(RELEASED);
    let is_over = waiting.is_over();
    if is_over {
        probe.reach(HEARD);
    }
    is_over
}

fn libraries() -> Libraries {
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    *LIBRARIES.get_or_init(|| {
        Module::new()
            .function_that_can_ask("is_over", |waiting: &Waiting| waiting.is_over())
            .function_that_can_ask("echo", |waiting: &Waiting, text: &str| {
                format!("{text} {}", waiting.is_over())
            })
            .function_that_can_ask("at_request_limit", follow::<AT_REQUEST_LIMIT>)
            .function("request_heard", || {
                let probe = &PROBES[AT_REQUEST_LIMIT];
                // One that never started has nothing to hear.
                !probe.has(STARTED) || probe.wait_for(HEARD)
            })
            .function_that_can_ask("at_time_limit", follow::<AT_TIME_LIMIT>)
            .function_that_can_ask("at_host_stop", follow::<AT_HOST_STOP>)
            .function_that_can_ask("at_vm_drop", hold::<AT_VM_DROP>)
            .function_that_can_ask("closed", hold::<CLOSED>)
            .function("closed_has_started", || PROBES[CLOSED].has(STARTED))
            .function("release_closed", || PROBES[CLOSED].reach(RELEASED))
            .function_that_can_ask("stopped_vm", follow::<STOPPED_VM>)
            .function_that_can_ask("other_vm", hold::<OTHER_VM>)
            .function_that_can_ask("on_its_own_thread", follow_elsewhere)
            .into_libraries()
    })
}

fn vm(limits: Limits) -> Vm {
    let mut vm = vm_with(vec![("native", Load::V2(libraries().v2))]);
    vm.limit(limits);
    vm
}

/// With a time limit, so that a script that waits in vain fails.
fn limits() -> Limits {
    Limits {
        time: Some(DEADLINE),
        ..Limits::default()
    }
}

/// Runs a script that a limit ends, or stops a request of, while its function runs. Other tests can have all threads for a while, so this
/// tries again with a longer limit until the function has started before it.
fn until_heard(test: usize, mut run: impl FnMut(Duration)) {
    let probe = &PROBES[test];
    for seconds in [1, 5, 25] {
        run(Duration::from_secs(seconds));
        if probe.has(STARTED) {
            break;
        }
    }
    assert!(probe.wait_for(HEARD), "the function was not told");
}

/// Stops the script of the handle once the function of this test runs.
fn stop_once_started(test: usize, handle: StopHandle) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let has_started = PROBES[test].wait_for(STARTED);
        handle.stop();
        assert!(has_started);
    })
}

#[test]
fn a_function_hears_that_somebody_waits() {
    for library in [Load::V1(libraries().v1), Load::V2(libraries().v2)] {
        let mut vm = vm_with(vec![("native", library)]);
        vm.limit(limits());
        let script = "assert(native.is_over() == false)
            assert(native.echo('pear') == 'pear false')";
        run_in(&mut vm, script).unwrap();
    }
}

#[test]
fn a_request_limit_tells_the_function() {
    until_heard(AT_REQUEST_LIMIT, |limit| {
        let mut vm = vm(Limits {
            request: Some(limit),
            ..limits()
        });
        // `request_heard` is asked while the script goes on, so it is the stop of the request that tells, not the end.
        run_in(
            &mut vm,
            "local task = require('@lute/task')
            local requests = require('@neoc/requests')
            local is_stopped = false
            requests.spawn(function()
                native.at_request_limit()
                note('after the call')
            end, function()
                is_stopped = true
            end)
            while not is_stopped do task.wait(0.01) end
            assert(native.request_heard())
            note('stopped')",
        )
        .unwrap();
        assert_eq!(NOTES.take(), ["stopped"]);
    });
}

#[test]
fn a_time_limit_tells_the_function() {
    until_heard(AT_TIME_LIMIT, |limit| {
        let mut vm = vm(Limits {
            time: Some(limit),
            ..Limits::default()
        });
        let error = run_in(&mut vm, "native.at_time_limit()").unwrap_err();
        assert!(error.contains("longer than its limit"), "{error}");
        // The VM is still there.
        let probe = &PROBES[AT_TIME_LIMIT];
        assert!(!probe.has(STARTED) || probe.wait_for(HEARD));
    });
}

#[test]
fn a_host_that_stops_the_script_tells_the_function() {
    let mut vm = vm(limits());
    let stopper = stop_once_started(AT_HOST_STOP, vm.stop_handle());
    run_in(&mut vm, "native.at_host_stop()").unwrap_err();
    stopper.join().unwrap();
    assert!(PROBES[AT_HOST_STOP].wait_for(HEARD));
}

#[test]
fn a_function_hears_it_after_the_vm_is_gone() {
    let mut vm = vm(limits());
    let stopper = stop_once_started(AT_VM_DROP, vm.stop_handle());
    run_in(&mut vm, "native.at_vm_drop()").unwrap_err();
    stopper.join().unwrap();
    drop(vm);
    PROBES[AT_VM_DROP].reach(RELEASED);
    assert!(PROBES[AT_VM_DROP].wait_for(HEARD));
}

#[test]
fn a_closed_coroutine_tells_nothing() {
    let mut vm = vm(limits());
    run_in(
        &mut vm,
        "local task = require('@lute/task')
        local running = coroutine.create(native.closed)
        assert(coroutine.resume(running))
        while not native.closed_has_started() do task.wait(0.001) end
        coroutine.close(running)
        -- The loop has had a turn with the coroutine closed.
        task.wait(0.001)
        native.release_closed()",
    )
    .unwrap();
    // The script has waited for the call.
    assert!(!PROBES[CLOSED].has(HEARD));
}

#[test]
fn only_the_call_of_the_stopped_vm_hears_it() {
    let _keeps_threads = KEEPS_THREADS.lock().unwrap_or_else(PoisonError::into_inner);
    let (send_handle, handle) = mpsc::channel::<StopHandle>();
    let stopped = thread::spawn(move || {
        let mut vm = vm(limits());
        send_handle.send(vm.stop_handle()).unwrap();
        run_in(&mut vm, "native.stopped_vm()").unwrap_err();
    });
    let other = thread::spawn(|| {
        let script = "assert(native.other_vm() == false)";
        run_in(&mut vm(limits()), script).unwrap();
    });
    let handle = handle.recv_timeout(DEADLINE).unwrap();
    assert!(PROBES[STOPPED_VM].wait_for(STARTED));
    assert!(PROBES[OTHER_VM].wait_for(STARTED));
    handle.stop();
    assert!(PROBES[STOPPED_VM].wait_for(HEARD));
    stopped.join().unwrap();
    PROBES[OTHER_VM].reach(RELEASED);
    other.join().unwrap();
}

#[test]
fn a_thread_that_the_function_started_can_ask() {
    let mut vm = vm(limits());
    let stopper = stop_once_started(ON_ITS_OWN_THREAD, vm.stop_handle());
    run_in(&mut vm, "native.on_its_own_thread()").unwrap_err();
    stopper.join().unwrap();
    assert!(PROBES[ON_ITS_OWN_THREAD].wait_for(HEARD));
}

#[test]
fn can_ask_is_only_for_a_function_on_another_thread() {
    let right = Shape {
        name: "f",
        parameters: &[],
        result: kind::NOTHING,
        flags: flag::ON_THREAD | flag::CAN_ASK,
    };
    for library in [right.v1(), right.v2(0)] {
        run_in(&mut vm_with(vec![("native", library)]), "").unwrap();
    }
    // The bits that have no meaning are as a `neoc` from before `CAN_ASK` sees that one.
    let wrong = [
        flag::CAN_ASK,
        flag::CAN_ASK | flag::FROM_NEOC,
        flag::CAN_ASK | flag::FROM_NEOC | flag::ON_THREAD,
        32,
        64,
        128,
        flag::ON_THREAD | 32,
        right.flags | 64,
    ];
    for flags in wrong {
        let shape = Shape { flags, ..right };
        for library in [shape.v1(), shape.v2(0)] {
            let error = run_in(&mut vm_with(vec![("native", library)]), "").unwrap_err();
            assert!(
                error.contains("'f' needs a newer version of neoc"),
                "{flags}: {error}"
            );
        }
    }
    // Only the second interface has objects.
    let object = Shape {
        result: kind::OBJECT,
        ..right
    };
    let error = run_in(&mut vm_with(vec![("native", object.v2(0))]), "").unwrap_err();
    assert!(
        error.contains("'f' is to run on another thread with an object"),
        "{error}"
    );
    let object = Shape {
        flags: flag::CAN_ASK,
        ..object
    };
    let error = run_in(&mut vm_with(vec![("native", object.v2(0))]), "").unwrap_err();
    assert!(
        error.contains("'f' needs a newer version of neoc"),
        "{error}"
    );
}
