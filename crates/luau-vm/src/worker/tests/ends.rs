//! Each way in which a script can be held up, ended in each way that a run can end.

use std::cell::Cell;

use super::*;
use crate::Stopper;

#[derive(Clone, Copy, Debug)]
enum Cause {
    Limit,
    WorkerFailure,
    Host,
}

const CAUSES: [Cause; 3] = [Cause::Limit, Cause::WorkerFailure, Cause::Host];

/// Enough for most scripts to come to what holds them up. If not, they have to end all the same.
const SOON: Duration = Duration::from_millis(200);

/// Runs this until the cause ends it, this long after its start, and checks what its host gets to know. Returns how long it took from then on.
fn end_by(cause: Cause, delay: Duration, mut vm: Vm, source: &str) -> Duration {
    let stopper = vm.stopper();
    let mut fails = String::new();
    let start = Instant::now();
    let expected = match cause {
        Cause::Limit => {
            vm.limit(Limits {
                time: Some(delay),
                memory: None,
            });
            "takes longer than its limit"
        }
        Cause::WorkerFailure => {
            let seconds = delay.as_secs_f64();
            fails = format!("task.spawn(vm.create('./echo').fill_after, {seconds})");
            "needs more memory"
        }
        Cause::Host => {
            thread::spawn(move || {
                thread::sleep(delay);
                stopper.stop();
            });
            "the script must end"
        }
    };
    let source = format!("{fails} {source}");
    let result = run_in(&mut with_notes(vm), &source).1;
    let error = result.err().unwrap_or_default();
    assert!(error.contains(expected), "{cause:?}, {source}: {error}");
    start.elapsed().saturating_sub(delay)
}

#[test]
fn whatever_holds_up_a_script_ends_with_its_run() {
    for source in [
        // The loop, for a time and for a call.
        "task.wait(60)",
        "vm.create('./busy').spin()",
        "vm.create('./echo').finish(60)",
        // A worker that is not ready.
        "vm.create('./loads_forever')",
        "vm.create('./echo').load('./loads_forever')",
        // Room for one more worker.
        "while true do pcall(function() vm.create('./starts_itself') end) end",
        // Nothing but itself.
        "while true do pcall(error) end",
        // Its cleanup.
        "coroutine.finally(coroutine.running(), function() while true do end end)",
    ] {
        for cause in CAUSES {
            let mut vm = vm_with_memory_limit().unwrap();
            vm.limit(Limits::default());
            let few = WorkerLimits {
                workers: 4,
                ..WorkerLimits::default()
            };
            vm.add_workers(few, vm_with_memory_limit);
            let time = end_by(cause, SOON, vm, source);
            // Less than what the end waits for a worker that does not stop.
            assert!(
                time < Duration::from_secs(4),
                "{cause:?}, {source}: {time:?}"
            );
        }
    }
}

/// It has started one that nothing can stop, so the script waits for that until 5 seconds after the end.
#[test]
fn the_wait_for_a_refused_worker_ends_with_the_run() {
    fn check<const INDEX: usize>(cause: Cause) {
        let mut vm = worker_vm().unwrap();
        vm.add_workers(WorkerLimits::default(), || {
            let mut vm = blocking_vm::<INDEX>()?;
            vm.limit(Limits {
                time: None,
                memory: Some(4 << 20),
            });
            Ok(vm)
        });
        let time = end_by(
            cause,
            SOON,
            vm,
            "vm.create('./starts_one_blocked_and_is_refused')",
        );
        assert!(time < Duration::from_secs(9), "{cause:?}: {time:?}");
        BLOCKING_GATES[INDEX].is_open.store(true, Ordering::Relaxed);
    }
    thread::scope(|scope| {
        scope.spawn(|| check::<4>(Cause::Limit));
        scope.spawn(|| check::<5>(Cause::WorkerFailure));
        scope.spawn(|| check::<6>(Cause::Host));
    });
}

/// The end of the run is only when the cleanup is done, so the limit still counts for that.
#[test]
fn a_limit_ends_the_cleanup_after_an_error_of_the_script() {
    for source in [
        "coroutine.finally(coroutine.running(), function() while true do end end) error('own')",
        "error(setmetatable({}, { __tostring = function() while true do end end }))",
    ] {
        let time = end_by(Cause::Limit, SOON, worker_vm().unwrap(), source);
        assert!(time < Duration::from_secs(4), "{source}: {time:?}");
    }
}

/// The host does that when it likes, so it is for the script that runs then, and no other.
#[test]
fn a_stop_is_only_for_the_script_that_runs() {
    let mut vm = with_notes(worker_vm().unwrap());
    let stopper = vm.stopper();
    for _ in 0..2 {
        stopper.stop();
        assert_eq!(run_in(&mut vm, "note('ran')"), ("ran".into(), Ok(())));
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(20));
                stopper.stop();
            });
            let result = run_in(&mut vm, "vm.create('./busy').spin()").1;
            assert_eq!(result, Err("the script must end".into()));
        });
    }
}

/// Its caller can catch what it hears, and end before the worker has told of its error.
#[test]
fn a_worker_that_cannot_take_a_call_has_failed_before_the_caller_hears_of_it() {
    let mut vm = vm_with_memory_limit().unwrap();
    vm.limit(Limits::default());
    for _ in 0..20 {
        let source = "pcall(vm.create('./echo').echo, string.rep('x', 5000000))";
        let error = run_in(&mut vm, source).1.unwrap_err();
        assert!(error.contains("needs more memory"), "{error}");
    }
}

thread_local! {
    /// How often scripts of this thread have called `act` and `act_later`.
    static ACTS: Cell<u32> = const { Cell::new(0) };
    /// What `stop` uses.
    static STOPPER: RefCell<Option<Stopper>> = const { RefCell::new(None) };
}

/// A VM whose scripts can call `stop`, which ends the run, and `act` and `act_later`, which are counted.
fn stoppable_vm() -> Vm {
    fn act() -> String {
        ACTS.set(ACTS.get() + 1);
        "acted".into()
    }
    fn stop() {
        STOPPER.with_borrow(|stopper| stopper.as_ref().unwrap().stop());
    }
    let mut vm = worker_vm().unwrap();
    STOPPER.set(Some(vm.stopper()));
    vm.offer(c"stop", stop).unwrap();
    vm.offer(c"act", act).unwrap();
    vm.offer_async(c"act_later", async || act()).unwrap();
    vm.offer_async(c"stop_later", async || stop()).unwrap();
    vm
}

/// Luau does not look for the end when it resumes a coroutine that begins with a function of Rust, or when C calls one. So each way to do that has to be
/// here: without the look in front of it, `act` runs. The end can only not reach what Luau's own code calls, such as a metamethod of an operator.
#[test]
fn we_call_no_function_of_rust_after_the_end() {
    for source in [
        // The next turn of the same round, and of the next one.
        "task.defer(stop) task.defer(act)",
        "task.defer(function() task.defer(act) end) task.defer(stop)",
        // A time that is over.
        "task.delay(0, act) task.defer(stop)",
        // A call that has not started, with and without another turn.
        "task.defer(function() task.spawn(act_later) end) task.defer(stop)",
        "task.defer(function() task.spawn(act_later) task.defer(math.abs, 1) end) task.defer(stop)",
        // Two that start together.
        "task.spawn(stop_later) task.spawn(act_later)",
        // What a coroutine, a task or the script has left for its end.
        "local one = coroutine.create(stop) coroutine.finally(one, act) task.defer(one)",
        "task.defer(coroutine.create(stop)) coroutine.finally(coroutine.running(), function() task.wait() end, act)",
        "coroutine.finally(coroutine.running(), stop) task.defer(act)",
        // One after the other.
        "local one = coroutine.create(function() end) coroutine.finally(one, act) coroutine.finally(one, stop) task.defer(one)",
        "coroutine.finally(coroutine.running(), act) coroutine.finally(coroutine.running(), stop)",
        "coroutine.finally(coroutine.running(), act) coroutine.finally(coroutine.running(), stop) error('own')",
        // To show something.
        "local shown = setmetatable({}, { __tostring = act }) task.defer(function() stop() error(shown) end)",
        "local shown = setmetatable({}, { __tostring = act }) print(setmetatable({}, { __tostring = stop }), shown)",
        // From inside of the script.
        "stop() task.spawn(act)",
        "stop() coroutine.resume(coroutine.create(act))",
        "stop() coroutine.wrap(act)()",
        "stop() act()",
        "pcall(stop) act()",
    ] {
        let result = run_in(&mut with_notes(stoppable_vm()), source).1;
        assert_eq!(result, Err("the script must end".into()), "{source}");
        assert_eq!(ACTS.get(), 0, "{source}");
    }
}

/// Nothing is left that the end could stop, but the host has not let the script finish.
#[test]
fn a_script_that_is_stopped_in_its_last_function_has_not_succeeded() {
    for (source, expected) in [
        ("task.defer(stop)", "the script must end"),
        (
            "coroutine.finally(coroutine.running(), stop)",
            "the script must end",
        ),
        (
            "task.defer(error) task.defer(stop)",
            "a task of the script failed",
        ),
        (
            "coroutine.finally(coroutine.running(), stop) error('own')",
            "main.luau:1: own",
        ),
    ] {
        let result = run_in(&mut stoppable_vm(), source).1;
        let error = result.unwrap_err();
        assert!(error.ends_with(expected), "{source}: {error}");
    }
}

/// The thread of a worker is not done with its cleanup, but has nothing more to say.
#[test]
fn a_worker_that_reaches_its_limit_tells_that_before_its_cleanup() {
    const INDEX: usize = 0;
    static HAS_CLEANED_UP: AtomicBool = AtomicBool::new(false);

    let mut vm = with_notes(worker_vm().unwrap());
    vm.add_workers(WorkerLimits::default(), || {
        let mut vm = vm_with_memory_limit()?;
        vm.offer(c"clean_up", || HAS_CLEANED_UP.store(true, Ordering::Relaxed))?;
        Ok(vm)
    });
    for (path, function) in [("cleans_up", "fill"), ("cleans_up_as_it_loads", "none")] {
        let source = format!(
            "note(select(2, pcall(function() vm.create('./{path}').{function}() end))) note('goes on')"
        );
        let (notes, result) = run_in(&mut vm, &source);
        if function == "fill" {
            assert_eq!(notes, "");
            assert!(result.unwrap_err().contains("needs more memory"));
        } else {
            assert!(notes.contains("needs more memory"), "{notes}");
            assert!(notes.ends_with("goes on"), "{notes}");
        }
        assert!(vm.wait_for_workers(Duration::from_secs(5)));
        assert!(!HAS_CLEANED_UP.load(Ordering::Relaxed));
    }
}

/// All have the time of the script, so there is one end to wait for.
#[test]
fn a_limit_of_time_for_the_vm_of_a_worker_does_nothing() {
    let mut vm = with_notes(worker_vm().unwrap());
    vm.add_workers(WorkerLimits::default(), || {
        let mut vm = worker_vm()?;
        vm.limit(Limits {
            time: Some(Duration::from_millis(1)),
            memory: None,
        });
        Ok(vm)
    });
    let source = "note(vm.create('./echo').finish(0.05))";
    assert_eq!(run_in(&mut vm, source), ("done".into(), Ok(())));
}

/// Its caller could catch what it hears, and do something before the script ends.
#[test]
fn a_worker_that_a_limit_stops_while_it_shows_an_error_tells_that_first() {
    let mut vm = with_notes(worker_vm().unwrap());
    vm.add_workers(WorkerLimits::default(), vm_with_memory_limit);
    for _ in 0..5 {
        let source = "pcall(vm.create('./echo').fail_too_large) note('goes on')";
        let (notes, result) = run_in(&mut vm, source);
        let error = result.unwrap_err();
        assert!(error.contains("needs more memory"), "{error}");
        assert_eq!(notes, "");
    }
}
