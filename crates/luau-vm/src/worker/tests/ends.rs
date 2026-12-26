//! Each way in which a script can be held up, ended in each way that a run can end.

use std::{cell::Cell, future::pending, sync::LazyLock};

use super::*;
use crate::{HeldOutput, Permissions, RunEnd};

const GUARDED: &[Module] = &[
    Module::of_functions(c"@neoc/task", task_functions),
    Module::of_functions(c"@neoc/vm", worker_functions),
    Module::of_functions(c"@neoc/guarded", task_functions),
    Module::of_functions(c"@neoc/counted", task_functions),
];

/// How many have asked for `@neoc/counted`, which only one test does.
static QUESTIONS: AtomicUsize = AtomicUsize::new(0);

/// Never says whether a script gets one of the last two, and holds the output meanwhile, as a question at a terminal does.
struct NeverAnswers;

impl Permissions for NeverAnswers {
    fn is_allowed(&self, module: &str) -> bool {
        !matches!(module, "@neoc/guarded" | "@neoc/counted")
    }

    fn ask(&self, module: &str, _: &str, end: &RunEnd) -> Result<(), String> {
        let _output = HeldOutput::new();
        if module == "@neoc/counted" {
            QUESTIONS.fetch_add(1, Ordering::Relaxed);
        }
        end.wait(pending::<()>());
        Err("nobody answers".into())
    }
}

fn guarded_vm() -> Result<Vm, Error> {
    let mut vm = Vm::without_native_code()?;
    let shop = Shop {
        _counted: Arc::default(),
    };
    vm.add_require(shop, GUARDED, NeverAnswers)?;
    vm.offer(c"count_questions", || QUESTIONS.load(Ordering::Relaxed))?;
    vm.add_workers(WorkerLimits::default(), guarded_worker_vm);
    Ok(vm)
}

fn guarded_worker_vm() -> Result<Vm, Error> {
    let mut vm = guarded_vm()?;
    vm.limit(Limits {
        time: None,
        memory: Some(4 << 20),
    });
    Ok(vm)
}

#[derive(Clone, Copy, Debug)]
enum Cause {
    Limit,
    WorkerFailure,
    Above,
}

const CAUSES: [Cause; 3] = [Cause::Limit, Cause::WorkerFailure, Cause::Above];

/// Enough for most scripts to come to what holds them up. If not, they have to end all the same.
const SOON: Duration = Duration::from_millis(200);

/// Runs this until the cause ends it, this long after its start, and checks what its host gets to know. Returns how long it took from then on.
fn end_by(cause: Cause, delay: Duration, mut vm: Vm, source: &str) -> Duration {
    let above = RunEnd::new();
    vm.end_with(&above);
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
        Cause::Above => {
            thread::spawn(move || {
                thread::sleep(delay);
                above.end();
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
        // An answer, also for a worker.
        "require('@neoc/guarded')",
        "vm.create('./echo').ask('@neoc/guarded')",
        // Nothing but itself.
        "while true do pcall(error) end",
        // Its cleanup.
        "coroutine.finally(coroutine.running(), function() while true do end end)",
    ] {
        for cause in CAUSES {
            let mut vm = guarded_vm().unwrap();
            let few = WorkerLimits {
                workers: 4,
                ..WorkerLimits::default()
            };
            vm.add_workers(few, guarded_worker_vm);
            let time = end_by(cause, SOON, vm, source);
            // Less than what the end waits for a worker that does not stop.
            assert!(
                time < Duration::from_secs(4),
                "{cause:?}, {source}: {time:?}"
            );
        }
    }
}

/// The question holds the output, for which the script waits in C, where nothing else reaches it.
#[test]
fn a_question_ends_with_the_run_while_the_script_waits_to_print() {
    for cause in CAUSES {
        let asked_before = QUESTIONS.load(Ordering::Relaxed);
        let source = "
            local before = count_questions()
            task.spawn(vm.create('./echo').ask, '@neoc/counted')
            while count_questions() == before do task.wait() end
            print('after a question')
            while true do end";
        // On a busy machine, the end can come before the question. Then this did not try anything.
        let mut delay = SOON;
        while QUESTIONS.load(Ordering::Relaxed) == asked_before {
            let time = end_by(cause, delay, guarded_vm().unwrap(), source);
            assert!(time < Duration::from_secs(4), "{cause:?}: {time:?}");
            delay *= 4;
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
        scope.spawn(|| check::<6>(Cause::Above));
    });
}

/// The end of the run is only when the cleanup is done, so the limit still counts for that.
#[test]
fn a_limit_ends_the_cleanup_after_an_error_of_the_script() {
    for source in [
        "coroutine.finally(coroutine.running(), function() while true do end end) error('own')",
        "error(setmetatable({}, { __tostring = function() while true do end end }))",
    ] {
        let time = end_by(Cause::Limit, SOON, guarded_vm().unwrap(), source);
        assert!(time < Duration::from_secs(4), "{source}: {time:?}");
    }
}

#[test]
fn a_script_does_not_start_after_the_end_above_it() {
    let above = RunEnd::new();
    let mut vm = with_notes(worker_vm().unwrap());
    vm.end_with(&above);
    assert_eq!(run_in(&mut vm, "note('ran')"), ("ran".into(), Ok(())));
    above.end();
    let (notes, result) = run_in(&mut vm, "note('ran')");
    assert_eq!((&*notes, result.is_err()), ("", true));
    // The end of one run is not that of the next.
    vm.end_with(&RunEnd::new());
    assert_eq!(run_in(&mut vm, "note('ran')"), ("ran".into(), Ok(())));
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
    /// What `stop` ends.
    static STOPPED: RefCell<RunEnd> = RefCell::default();
}

/// A VM whose scripts can call `stop`, which ends the run, and `act` and `act_later`, which are counted.
fn stoppable_vm() -> Vm {
    fn act() {
        ACTS.set(ACTS.get() + 1);
    }
    let mut vm = worker_vm().unwrap();
    let above = RunEnd::new();
    vm.end_with(&above);
    STOPPED.set(above);
    vm.offer(c"stop", || STOPPED.with_borrow(RunEnd::end))
        .unwrap();
    vm.offer(c"act", act).unwrap();
    vm.offer_async(c"act_later", async || act()).unwrap();
    vm.offer_async(c"stop_later", async || STOPPED.with_borrow(RunEnd::end))
        .unwrap();
    vm
}

/// Luau does not look for the end when it resumes a coroutine that begins with a function of Rust. So each way to do that has to be here: without the
/// look in front of it, `act` runs.
#[test]
fn no_function_of_rust_runs_after_the_end() {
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

#[test]
fn what_is_over_before_its_start_is_not_even_compiled() {
    let above = RunEnd::new();
    above.end();
    let mut vm = Vm::new().unwrap();
    vm.end_with(&above);
    let result = vm.run(c"=test", b"this is no Luau");
    assert_eq!(result, Err("the script must end".into()));
}

/// The host can stop one worker by itself. The script goes on.
#[test]
fn a_worker_also_ends_with_what_its_own_vm_was_given() {
    static OF_WORKERS: LazyLock<RunEnd> = LazyLock::new(RunEnd::new);

    let mut vm = with_notes(worker_vm().unwrap());
    vm.add_workers(WorkerLimits::default(), || {
        let mut vm = worker_vm()?;
        vm.end_with(&OF_WORKERS);
        Ok(vm)
    });
    vm.offer(c"end_workers", || OF_WORKERS.end()).unwrap();
    let source = "
        local busy = vm.create('./busy')
        task.delay(0.05, end_workers)
        note(select(2, pcall(busy.spin)))
        note(select(2, pcall(function() vm.create('./echo') end)))";
    let (notes, result) = run_in(&mut vm, source);
    assert_eq!(result, Ok(()));
    assert_eq!(
        notes,
        "nothing in the worker goes on with this call main.luau:5: the script must end"
    );
}

/// It cannot tell of its own limit, because it is in a function of Rust. Its script has no limit.
#[test]
fn nobody_waits_for_ever_for_a_worker_that_is_held_up_past_its_limit() {
    fn check<const INDEX: usize>(source: &str) -> (String, Result<(), Error>) {
        let mut vm = with_notes(worker_vm().unwrap());
        vm.add_workers(WorkerLimits::default(), || {
            let mut vm = blocking_vm::<INDEX>()?;
            vm.limit(Limits {
                time: Some(SOON),
                memory: None,
            });
            Ok(vm)
        });
        let start = Instant::now();
        let result = run_in(&mut vm, source);
        let time = start.elapsed();
        assert!(time < Duration::from_secs(9), "{source}: {time:?}");
        BLOCKING_GATES[INDEX].is_open.store(true, Ordering::Relaxed);
        result
    }
    thread::scope(|scope| {
        scope.spawn(|| {
            let (notes, result) = check::<7>("pcall(vm.create('./gate').wait) note('goes on')");
            assert_eq!((&*notes, result), ("", Err(HELD_UP.into())));
        });
        scope.spawn(|| {
            let source = "note(select(2, pcall(function() vm.create('./starts_at_gate') end)))";
            let (notes, result) = check::<8>(source);
            assert!(notes.ends_with(HELD_UP), "{notes}");
            assert_eq!(result, Ok(()));
        });
    });
}

/// Its caller could catch what it hears, and do something before the script ends.
#[test]
fn a_worker_that_a_limit_stops_while_it_shows_an_error_tells_that_first() {
    fn vm_with_time_limit() -> Result<Vm, Error> {
        let mut vm = worker_vm()?;
        vm.limit(Limits {
            time: Some(Duration::from_millis(200)),
            memory: None,
        });
        Ok(vm)
    }
    let mut vm = with_notes(worker_vm().unwrap());
    let mut check = |new_vm: fn() -> Result<Vm, Error>, function, expected| {
        vm.add_workers(WorkerLimits::default(), new_vm);
        for _ in 0..5 {
            let source = format!("pcall(vm.create('./echo').{function}) note('goes on')");
            let (notes, result) = run_in(&mut vm, &source);
            let error = result.unwrap_err();
            assert!(error.contains(expected), "{error}");
            assert_eq!(notes, "");
        }
    };
    check(
        vm_with_time_limit,
        "fail_for_ever",
        "takes longer than its limit",
    );
    check(vm_with_memory_limit, "fail_too_large", "needs more memory");
}
