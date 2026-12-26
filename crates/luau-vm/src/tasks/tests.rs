//! Waiting, where the features do not show it from outside.

use std::{
    cell::{Cell, RefCell},
    future::pending,
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use tokio::time::sleep;

use crate::{
    Coded, Error, Everything, Files, Module, TASK_FAILED, Vm,
    limits::Limits,
    task_functions,
    tests::{ALLOCATIONS_LEFT, PanicsWhenDropped},
    time_functions,
};

thread_local! {
    static NOTES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static RUNNING: Cell<usize> = const { Cell::new(0) };
}

/// Counts the calls that are running, or were not dropped.
struct Running;

impl Running {
    fn new() -> Self {
        RUNNING.set(RUNNING.get() + 1);
        Self
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.set(RUNNING.get() - 1);
    }
}

async fn echo(milliseconds: f64, text: &str) -> String {
    let _running = Running::new();
    sleep(Duration::from_secs_f64(milliseconds / 1000.0)).await;
    text.to_owned()
}

async fn never() {
    let _running = Running::new();
    pending().await
}

async fn fail(text: &str) -> Result<f64, Coded> {
    tokio::task::yield_now().await;
    Err(Coded::new(&io::Error::other(text), "bad_day"))
}

async fn panics() {
    tokio::task::yield_now().await;
    panic!("a bug")
}

const TASK: Module = Module {
    name: c"@neoc/task",
    functions: task_functions,
    modules: Vec::new,
    refused: Vec::new,
    methods_of: None,
};
const TIME: Module = Module {
    name: c"@neoc/time",
    functions: time_functions,
    ..TASK
};
const MODULES: &[Module] = &[TASK, TIME];

/// Files that wait or yield, and what is in them. Some of them try to go on after that.
const WAITING_FILES: [(&str, &str); 3] = [
    ("/shop/waits.luau", "task.wait()"),
    (
        "/shop/escapes.luau",
        "task.defer(function(me)
            task.defer(me)
            for _, resume in { task.spawn, coroutine.resume } do
                note((string.gsub(select(-1, pcall(resume, me)), '^.*: ', '')))
            end
        end, coroutine.running())
        task.wait()",
    ),
    (
        "/shop/yields.luau",
        "task.defer(coroutine.resume, coroutine.running()) coroutine.yield()",
    ),
];

struct WaitingFiles;

impl Files for WaitingFiles {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(Path::new("/shop").join(name))
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.to_owned()
    }

    fn real_path(&self, file: &Path) -> Option<PathBuf> {
        WAITING_FILES
            .iter()
            .any(|(known, _)| file == Path::new(known))
            .then(|| file.to_owned())
    }

    fn is_directory(&self, path: &Path) -> bool {
        path == Path::new("/shop")
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        let (_, source) = WAITING_FILES
            .iter()
            .find(|(known, _)| file == Path::new(known))
            .ok_or(io::ErrorKind::NotFound)?;
        Ok(format!("local task = require('@neoc/task') {source} note('went on') return 1").into())
    }

    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
}

fn vm() -> Vm {
    with_functions(Vm::new().unwrap())
}

fn with_functions(mut vm: Vm) -> Vm {
    vm.add_require(WaitingFiles, MODULES, Everything).unwrap();
    vm.offer(c"note", |text: &str| {
        NOTES.with_borrow_mut(|notes| notes.push(text.to_owned()));
    })
    .unwrap();
    vm.report_failed_tasks(|error| {
        NOTES.with_borrow_mut(|notes| notes.push(format!("!{error}")));
    });
    vm.offer(c"running", || RUNNING.get()).unwrap();
    vm.offer_async(c"echo", echo).unwrap();
    vm.offer_async(c"never", never).unwrap();
    vm.offer_async(c"fail", fail).unwrap();
    vm.offer_async(c"panics", panics).unwrap();
    vm.offer_async(c"increment", async |count: u64| count + 1)
        .unwrap();
    vm
}

/// The notes of the script, with the errors of its tasks behind a `!`, one after the other, and how it ended.
fn run_in(vm: &mut Vm, source: &str) -> (String, Result<(), Error>) {
    NOTES.take();
    let source = format!("local task = require('@neoc/task') {source}");
    let result = vm.run(c"@main.luau", source.as_bytes());
    assert_eq!(RUNNING.get(), 0, "a call was left");
    (NOTES.take().join(" "), result)
}

/// The same for a script that must not fail.
fn notes(source: &str) -> String {
    let (notes, result) = run_in(&mut vm(), source);
    result.unwrap();
    notes
}

fn failure(source: &str) -> (String, String) {
    let (notes, result) = run_in(&mut vm(), source);
    (notes, result.unwrap_err())
}

#[test]
fn tasks_run_in_the_order_of_lute() {
    let source = "
        local function say(...) note(table.concat({ ... }, '-')) end
        task.spawn(function() say('spawned') task.wait() say('waited') end)
        task.defer(say, 'deferred')
        task.defer(function() say('a1') task.deferSelf() say('a2') end)
        task.defer(function() say('b1') task.deferSelf() say('b2') task.wait(0.01) say('late') end)
        say('main')";
    assert_eq!(
        notes(source),
        "spawned main deferred a1 b1 waited a2 b2 late"
    );
}

#[test]
fn everything_waits_at_the_same_time() {
    let start = Instant::now();
    let source = "
        for i = 1, 100 do task.spawn(function() note(echo(100, 'x')) end) end
        for i = 1, 100 do task.spawn(function() assert(task.wait(0.1) >= 0.1) end) end";
    assert_eq!(notes(source).len(), 199);
    let time = start.elapsed();
    assert!((100..2000).contains(&time.as_millis()), "{time:?}");
}

#[test]
fn arguments_arrive_with_their_nils() {
    let source = "
        local function count(...) note(select('#', ...) .. tostring((select(2, ...)))) end
        task.defer(count, 1, nil, nil)
        task.delay(0, count, nil, 2)
        task.spawn(count, nil, nil)
        local waits = task.spawn(function(...) count(coroutine.yield()) end)
        task.defer(waits, nil, 'x', nil)";
    assert_eq!(notes(source), "2nil 3nil 3x 22");
}

#[test]
fn an_async_function_returns_and_raises_as_any_other() {
    let source = "
        note(echo(0, 'tea'))
        note(tostring(increment(9007199254740992)))
        local ok, error = pcall(fail, 'rain')
        note(error.code .. ':' .. error.message .. ':' .. tostring(error))
        note(select(2, pcall(panics)))
        note(select(2, pcall(echo, 1)))
        note(select(2, pcall(increment, -1)))";
    assert_eq!(
        notes(source),
        "tea 9007199254740993 bad_day:rain:rain panics: a bug missing argument #2 to 'echo' (string expected) invalid argument #1 to 'increment' (whole number from 0 to 18446744073709551615 expected)"
    );
}

#[test]
fn closing_a_coroutine_drops_what_it_waits_for() {
    let start = Instant::now();
    let source = "
        for case, start in { never, function() task.wait(60) end, function() error('it ran') end } do
            local waiting = if case < 3 then task.spawn(start) else task.delay(60, start, 1)
            coroutine.finally(waiting, function(how) note(how) end)
            task.wait()
            note(running())
            assert(coroutine.close(waiting))
            assert(coroutine.status(waiting) == 'dead')
            task.wait()
            note(running())
        end";
    assert_eq!(notes(source), "1 cancelled 0 0 cancelled 0 0 cancelled 0");
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_script_that_fails_goes_on_with_its_tasks() {
    let others = "
        task.spawn(function()
            coroutine.finally(coroutine.running(), function() note('cleans') end)
            task.wait(0.01)
        end)
        task.delay(0.03, note, 'last')
        ";
    let mut vm = vm();
    for (end, reports) in [
        ("error('over')", "!main.luau:7: over"),
        ("task.deferSelf() error('over')", "!main.luau:7: over"),
        (
            "task.deferSelf() error(setmetatable({}, { __tostring = function() return 'own' end }))",
            "!own",
        ),
        (
            "task.deferSelf() error(setmetatable({}, { __tostring = function() error('bad') end }))",
            "!main.luau:7: bad",
        ),
        (
            "error(setmetatable({}, { __tostring = function() task.defer(error, 'late') return 'own' end }))",
            "!own !late",
        ),
    ] {
        let (notes, result) = run_in(&mut vm, &format!("{others}{end}"));
        assert_eq!(notes, format!("{reports} cleans last"));
        assert_eq!(result.unwrap_err(), TASK_FAILED);
        assert_eq!(run_in(&mut vm, "note('next')"), ("next".into(), Ok(())));
    }
}

/// Its tasks can go on for long.
#[test]
fn nothing_keeps_what_a_failed_script_had() {
    let mut vm = vm();
    vm.register(c"collect", |state| {
        state.collect();
        state.return_nothing()
    })
    .unwrap();
    let source = "
        local weak = setmetatable({}, { __mode = 'v' })
        task.defer(function() collect() note(if weak[1] then 'kept' else 'gone') end)
        local held = {}
        weak[1] = held
        error('own', 0)";
    assert_eq!(run_in(&mut vm, source).0, "!own gone");
}

#[test]
fn an_error_ends_its_task_and_the_others_go_on() {
    let source = "
        task.spawn(error, 'first', 0)
        task.defer(error, 'third', 0)
        local rains = task.delay(0.01, fail, 'rain')
        note('second')
        while coroutine.status(rains) ~= 'dead' do task.wait() end
        task.resume(coroutine.create(error), setmetatable({}, { __tostring = function() return 'own' end }))
        task.spawn(error, setmetatable({}, { __tostring = function() error({}) end }))
        note('last')";
    assert_eq!(
        failure(source),
        (
            "!first second !third !rain !own !an error that cannot be shown last".into(),
            TASK_FAILED.into()
        )
    );
    // That of the script too. Only if nothing is left to do, it is the result.
    let source = "task.spawn(error, 'first') task.delay(0.01, note, 'goes on') error('ends', 0)";
    assert_eq!(
        failure(source),
        ("!first !ends goes on".into(), TASK_FAILED.into())
    );
    let source = "task.spawn(error, 'first') error('ends', 0)";
    assert_eq!(failure(source), ("!first".into(), "ends".into()));
    // Whoever has resumed it goes on too, however it did so. That can be for long, so the error is told before.
    for resume in [
        "task.resume(script)",
        "coroutine.wrap(task.resume)(script)",
        "table.sort({ 2, 1 }, function() pcall(task.resume, script) return false end)",
    ] {
        let source = format!(
            "local script = coroutine.running()
            task.defer(function() {resume} note('goes on') task.wait() note('waited') end)
            task.defer(note, 'other')
            coroutine.yield()
            error('ends', 0)"
        );
        assert_eq!(
            failure(&source),
            ("!ends goes on other waited".into(), TASK_FAILED.into())
        );
    }
    let source = "
        local function clean() task.spawn(note, 'cleans') task.spawn(error, 'badly', 0) note('up') end
        coroutine.finally(coroutine.running(), clean)
        error('ends', 0)";
    assert_eq!(
        failure(source),
        ("!ends cleans !badly up".into(), TASK_FAILED.into())
    );
    // The next script starts afresh.
    let mut vm = vm();
    assert!(run_in(&mut vm, "task.spawn(error, 'lost')").1.is_err());
    assert_eq!(run_in(&mut vm, "note('on')"), ("on".into(), Ok(())));
}

#[test]
fn what_a_coroutine_leaves_for_its_end_runs() {
    let source = "
        local is_finished = false
        task.spawn(function()
            coroutine.finally(coroutine.running(), function(how)
                task.wait()
                note('task-' .. how .. '-' .. echo(1, 'waited'))
                is_finished = true
            end)
            task.wait()
        end)
        coroutine.finally(coroutine.running(), function(how)
            while not is_finished do task.wait() end
            note('main-' .. how)
        end)
        note('open')";
    assert_eq!(notes(source), "open task-finished-waited main-finished");
    let source = "
        coroutine.finally(coroutine.running(), function(how, why) note(how .. ':' .. why) end)
        task.wait()
        error('no')";
    assert_eq!(
        failure(source),
        (
            "!main.luau:4: no error:main.luau:4: no".into(),
            TASK_FAILED.into()
        )
    );
    // A task has time for all of it, and its error is told once. One in what it leaves is another.
    let source = "
        task.spawn(function()
            coroutine.finally(coroutine.running(), function() task.wait(0.01) note('cleaned up') end)
            error('no', 0)
        end)
        task.spawn(function()
            coroutine.finally(coroutine.running(), function() error('worse', 0) end)
            error(5)
        end)
        task.spawn(function()
            coroutine.finally(coroutine.running(), function() error(2, 0) end)
            error(1, 0)
        end)
        for _, odd in { 0 / 0, vector.create(0 / 0, 0, 0) } do
            task.spawn(function()
                coroutine.finally(coroutine.running(), function() end)
                error(odd, 0)
            end)
        end
        note('open')";
    assert_eq!(
        failure(source),
        (
            "!no !main.luau:8: 5 !worse !1 !2 !nan !nan, 0, 0 open cleaned up".into(),
            TASK_FAILED.into()
        )
    );
    let source = "
        task.spawn(function()
            coroutine.finally(coroutine.running(), function() error(setmetatable({}, { __tostring = function() return 'new' end })) end)
            error(nil)
        end)
        task.spawn(function()
            coroutine.finally(coroutine.running(), function() error(vector.create(0 / 0, 0, 0), 0) end)
            error(0 / 0, 0)
        end)";
    assert_eq!(failure(source).0, "!nil !new !nan !nan, 0, 0");
    let source =
        "coroutine.finally(coroutine.running(), function() task.wait() error('late', 0) end)";
    assert_eq!(failure(source), ("!late".into(), TASK_FAILED.into()));
}

/// As in Lute.
#[test]
fn a_script_that_waits_for_nothing_ends() {
    assert_eq!(
        notes("task.delay(0.01, note, 'last') coroutine.yield() note('never')"),
        "last"
    );
    let source = "local main = coroutine.running() task.delay(0.01, task.resume, main) coroutine.yield() note('on')";
    assert_eq!(notes(source), "on");
}

#[test]
fn nothing_else_can_resume_a_coroutine_that_waits() {
    for wait in [
        "note(tostring(task.wait(0.02) >= 0.02))",
        "note(echo(20, 'true'))",
        "task.deferSelf() note('true')",
    ] {
        let source = format!(
            "local function why(...) note((string.gsub(select(-1, pcall(...)), '^main.luau:%d+: ', ''))) end
            local waits = task.spawn(function() {wait} note(coroutine.yield()) end)
            why(task.spawn, waits, 'x')
            why(task.resume, waits, 'x')
            why(task.defer, waits, 'x')
            why(task.delay, 0, waits, 'x')
            why(coroutine.resume, waits, 'x')
            assert(coroutine.status(waits) == 'suspended')
            while not coroutine.resume(waits, 'yielded') do task.wait() end
            local wrapped = coroutine.wrap(function() {wait} end)
            wrapped()
            why(wrapped)"
        );
        assert_eq!(
            notes(&source),
            "cannot resume thread with status waiting \
             cannot resume thread with status waiting \
             this coroutine is already waiting or deferred \
             this coroutine is already waiting or deferred \
             cannot resume waiting coroutine \
             true yielded \
             cannot resume waiting coroutine true"
        );
    }
    // Once closed, it waits for nothing.
    let source = "
        local waits = task.spawn(task.wait, 60)
        coroutine.close(waits)
        note(select(2, coroutine.resume(waits)))";
    assert_eq!(notes(source), "cannot resume dead coroutine");
    // One from `defer` or `delay` does not wait yet, and has its turn only once if `spawn` takes it.
    let source = "
        for _, start in { task.defer, function(f) return task.delay(0.01, f) end } do
            task.spawn(start(function() note('once') coroutine.yield() note('twice') end))
        end";
    assert_eq!(notes(source), "once once");
}

#[test]
fn resuming_a_coroutine_is_otherwise_as_in_luau() {
    let source = "
        local function numbers(...) for n = 1, select('#', ...) do coroutine.yield(n, ...) end error('end') end
        local steps = coroutine.create(numbers)
        note(table.concat({ select(2, coroutine.resume(steps, 'a', 'b')) }, '-'))
        coroutine.resume(steps)
        note(select(2, coroutine.resume(steps)))
        note(select(2, coroutine.resume(steps)))
        local wrapped = coroutine.wrap(numbers)
        note(table.concat({ wrapped('c') }, '-'))
        note(select(2, pcall(function() wrapped() end)))
        note(select(2, pcall(function() coroutine.resume(5) end)))
        note(select(2, pcall(function() coroutine.wrap(5) end)))
        local cleans = coroutine.create(function() error('no', 0) end)
        coroutine.finally(cleans, function() task.wait() note('cleaned') end)
        note(tostring(coroutine.resume(cleans)))";
    assert_eq!(
        notes(source),
        "1-a-b main.luau:2: end cannot resume dead coroutine 1-c main.luau:10: main.luau:2: end \
         main.luau:11: invalid argument #1 to 'resume' (thread expected, got number) \
         main.luau:12: invalid argument #1 to 'wrap' (function expected, got number) cleaned false"
    );
}

#[test]
fn what_cannot_be_scheduled_is_an_error() {
    let source = "
        local function why(...) note((string.gsub(select(2, pcall(...)), '^main.luau:%d+: ', ''))) end
        local dead = task.spawn(function() end)
        local waits = task.spawn(function() task.wait(0.01) end)
        why(task.spawn, dead)
        why(task.spawn, coroutine.running())
        why(task.delay, 0, waits)
        why(task.spawn)
        why(task.delay, 1)
        why(task.delay, 1, 'soon')
        why(task.resume, print)
        why(task.delay, 'soon', print)
        why(task.delay, {}, print)
        why(task.wait, newproxy())
        why(task.deferSelf, 1)
        why(table.sort, { 2, 1 }, function() task.wait() end)
        why(function() return setmetatable({}, { __index = never }).x end)";
    let waits_here = "cannot wait here: a metamethod, or a function that Luau's library calls, must return at once";
    let expected = [
        "cannot resume thread with status dead",
        "cannot resume thread with status running",
        "this coroutine is already waiting or deferred",
        "task.spawn: Expected a thread or function as the first argument.",
        "can only pass threads or functions to task.spawn",
        "can only pass threads or functions to task.spawn",
        "Expected a thread as the first argument.",
        "invalid type string passed into task.delay",
        "invalid type table passed into task.delay",
        "invalid argument #1 to 'wait' (duration expected, got userdata)",
        "task.deferSelf does not take any arguments",
        waits_here,
        waits_here,
    ];
    assert_eq!(notes(source), expected.join(" "));
}

/// As in Lute: it is an error then, but for one that has returned or was closed only with arguments. After that error it is one that has failed.
#[test]
fn a_coroutine_that_has_ended_can_get_a_turn() {
    const DEAD: &str = "!cannot resume dead coroutine";
    const FAILED: &str = "!cannot resume non-suspended coroutine";
    for end in ["coroutine.resume(ended)", "coroutine.close(ended)"] {
        for schedule in [
            "task.defer",
            "function(...) return task.delay(0.01, ...) end",
        ] {
            let source = format!(
                "local schedule = {schedule}
                local ended = coroutine.create(function() end)
                {end}
                assert(schedule(ended) == ended)
                task.wait(0.02)
                note('nothing')
                schedule(ended, 1, 2)
                schedule(ended)
                task.wait(0.02)
                note(coroutine.status(ended))"
            );
            let expected = format!("nothing {DEAD} {FAILED} dead");
            assert_eq!(failure(&source), (expected, TASK_FAILED.into()), "{source}");
        }
    }
    let source = "
        local failed = coroutine.create(error)
        coroutine.resume(failed)
        task.defer(failed)
        assert(task.defer(failed, 1, 2) == failed)
        assert(not coroutine.resume(failed))
        note('open')";
    assert_eq!(
        failure(source),
        (format!("open {FAILED} {FAILED}"), TASK_FAILED.into())
    );
    // As many as Lute takes. Unlike there, it is dead all the time, so closing it once more changes nothing.
    let source = "
        local ended = task.spawn(function() end)
        task.defer(ended, table.unpack(table.create(7998, 1)))
        note(coroutine.status(ended))
        coroutine.close(ended)";
    assert_eq!(
        failure(source),
        (format!("dead {DEAD}"), TASK_FAILED.into())
    );
    let start = Instant::now();
    notes("task.delay(0.05, task.spawn(function() end))");
    assert!(start.elapsed() >= Duration::from_millis(50));
}

/// Where Luau cannot wait, its finalizers run before it has lost the turn that it had.
#[test]
fn a_finalizer_can_give_its_ended_coroutine_a_turn() {
    let source = "
        local ends
        ends = coroutine.create(function()
            coroutine.finally(coroutine.running(), function()
                local _, found = pcall(task.defer, ends)
                note(if found == ends then 'taken' else tostring(found))
            end)
            coroutine.yield()
        end)
        coroutine.resume(ends)
        task.defer(ends)
        table.sort({ 1, 2 }, function() coroutine.resume(ends) return false end)
        note(coroutine.status(ends))";
    assert_eq!(notes(source), "taken dead");
}

#[test]
fn a_coroutine_with_too_many_results_for_who_resumes_it_has_ended() {
    let start = Instant::now();
    let source = "
        local function many() return table.unpack(table.create(7999, 1)) end
        local function check(ends, call)
            note((string.gsub(select(2, pcall(call, ends)), '^.*: ', '')))
            note(coroutine.status(ends))
        end
        check(task.delay(60, many), coroutine.resume)
        local wrapped
        local call = coroutine.wrap(function() wrapped = coroutine.running() coroutine.yield() return 1, many() end)
        call()
        task.delay(60, wrapped)
        check(wrapped, call)";
    assert_eq!(
        notes(source),
        "too many results to resume dead too many results to resume dead"
    );
    assert!(start.elapsed() < Duration::from_secs(30));
}

/// Otherwise a script could fail without a word.
#[test]
fn an_error_with_the_text_for_reported_ones_was_not_reported() {
    let mut vm = vm();
    for (source, was_reported) in [
        (format!("error('{TASK_FAILED}', 0)"), false),
        ("task.spawn(error)".into(), true),
        (
            format!("task.spawn(error) error('{TASK_FAILED}', 0)"),
            false,
        ),
        ("local".into(), false),
    ] {
        let error = run_in(&mut vm, &source).1.unwrap_err();
        assert_eq!(vm.was_reported(&error), was_reported, "{source}");
    }
}

#[test]
fn odd_times_are_no_time_or_a_very_long_one() {
    let source = "
        for _, time in { -1, 0/0, -math.huge, 'soon', true, {} } do assert(task.wait(time) < 10) end
        local waits = task.spawn(function() task.wait(math.huge) end)
        task.wait(0.01)
        note(coroutine.status(waits))
        coroutine.close(waits)";
    assert_eq!(notes(source), "suspended");
}

/// Lute has whole milliseconds, so less than one is no time, and does not change the order of two tasks.
#[test]
fn a_time_has_whole_milliseconds() {
    let milliseconds = |seconds| super::clamped_duration(seconds).as_micros() as f64 / 1000.0;
    for (seconds, expected) in [
        (0.000_999, 0.0),
        (0.001, 1.0),
        (0.001_999, 1.0),
        (-1.0, 0.0),
        (f64::NAN, 0.0),
        (f64::INFINITY, 1e12),
    ] {
        assert_eq!(milliseconds(seconds), expected, "{seconds}");
    }
}

#[test]
fn a_duration_is_a_time_and_other_userdata_is_not() {
    let source = "
        local time = require('@neoc/time')
        assert(task.wait(time.milliseconds(30)) >= 0.03)
        local function why(...) note((select(2, pcall(...)))) end
        why(task.wait, time.now())
        why(task.delay, newproxy(true), print)";
    let expected = [
        "invalid argument #1 to 'wait' (duration expected, got instant)",
        "invalid argument #1 to 'delay' (duration expected, got userdata)",
    ];
    assert_eq!(notes(source), expected.join(" "));
}

#[test]
fn a_module_that_waits_does_not_go_on() {
    for name in ["waits", "yields"] {
        let source = format!("note(select(2, pcall(require, './{name}')))");
        assert!(notes(&source).ends_with("module can not yield"), "{name}");
    }
    let source = "pcall(require, './escapes')";
    assert_eq!(
        notes(source),
        "cannot resume thread with status dead cannot resume dead coroutine"
    );
}

#[test]
fn tasks_inside_each_other_end_in_an_error_and_not_in_a_crash() {
    let source = "local function again() task.spawn(again) end again()";
    assert!(failure(source).0.contains("stack overflow"));
    // Also if showing an error makes the next one.
    let source = "
        local again
        again = setmetatable({}, { __tostring = function() task.spawn(error, again) return 'again' end })
        task.spawn(error, again)";
    assert_eq!(failure(source).1, TASK_FAILED);
    let source = "
        local again
        again = setmetatable({}, { __tostring = function() again() end, __call = function() error(again) end })
        task.spawn(function() again() end)
        task.spawn(error, setmetatable({}, { __tostring = function() task.wait() end }))
        note('goes on')";
    assert!(failure(source).0.ends_with(" goes on"));
    // What shows an error ends then.
    let source = "
        local show = function() task.delay(60, coroutine.running()) return 'shown' end
        task.spawn(error, setmetatable({}, { __tostring = show }))";
    let start = Instant::now();
    assert_eq!(failure(source).0, "!shown");
    assert!(start.elapsed() < Duration::from_secs(30));
}

#[test]
fn what_a_failed_script_leaves_for_its_end_can_wait() {
    for (finalizer, expected) in [
        ("coroutine.yield()", "!main.luau:2: no cleans"),
        ("task.wait()", "!main.luau:2: no cleans up"),
    ] {
        let source = format!(
            "coroutine.finally(coroutine.running(), function() note('cleans') {finalizer} note('up') end)
            error('no')"
        );
        assert_eq!(failure(&source), (expected.into(), TASK_FAILED.into()));
    }
}

/// Whether the script takes its result, or has closed the coroutine that waits for it.
#[test]
fn an_error_that_panics_when_dropped_ends_nothing_else() {
    async fn fails_badly() -> Result<(), PanicsWhenDropped> {
        Err(PanicsWhenDropped)
    }
    async fn panics_badly() {
        std::panic::panic_any(PanicsWhenDropped)
    }
    let mut vm = vm();
    vm.offer_async(c"fails_badly", fails_badly).unwrap();
    vm.offer_async(c"panics_badly", panics_badly).unwrap();
    let source = "
        for _, bad in { fails_badly, panics_badly } do
            note(select(2, pcall(bad)))
            local waits
            task.defer(function() coroutine.close(waits) end)
            waits = task.spawn(bad)
            task.wait()
            task.wait()
        end";
    assert_eq!(
        run_in(&mut vm, source),
        (
            "fails_badly: panicked panics_badly: panicked".into(),
            Ok(())
        )
    );
}

#[test]
fn an_error_is_not_lost_when_what_is_left_for_the_end_never_finishes() {
    let source = "
        coroutine.finally(coroutine.running(), function() coroutine.yield() end)
        error('lost')";
    assert_eq!(failure(source).0, "!main.luau:3: lost");
    let source = "
        local cleans_up
        task.spawn(function()
            coroutine.finally(coroutine.running(), function() cleans_up = coroutine.running() task.wait(60) end)
            error('lost')
        end)
        coroutine.close(cleans_up)
        note('closed')";
    assert_eq!(
        failure(source),
        ("!main.luau:5: lost closed".into(), TASK_FAILED.into())
    );
}

#[test]
fn a_coroutine_that_something_else_resumed_can_go_on_and_wait() {
    let start = Instant::now();
    let source = "
        local function work() note('ran') task.wait() note('end') end
        assert(coroutine.resume(task.delay(60, work)))
        assert(coroutine.resume(task.defer(work)))
        local asks = task.defer(function() coroutine.yield() note('asks') end)
        coroutine.resume(asks)
        -- This one has ended, so its time holds up nothing.
        coroutine.resume(task.delay(60, note, 'x'), 'ended')";
    assert_eq!(notes(source), "ran ran ended asks end end");
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn what_a_task_yields_goes_nowhere() {
    let source = "
        local many = table.create(7900, 1)
        local asks = task.spawn(function() note(tostring(select('#', coroutine.yield(table.unpack(many))))) end)
        task.defer(asks, table.unpack(many))";
    assert_eq!(notes(source), "7900");
}

#[test]
fn the_errors_of_close_say_where() {
    let source = "
        note(select(2, pcall(function() coroutine.close(coroutine.running()) end)))
        note(select(2, pcall(function() coroutine.close(5) end)))";
    assert_eq!(
        notes(source),
        "main.luau:2: cannot close running coroutine main.luau:3: invalid argument #1 to 'close' (thread expected, got number)"
    );
}

#[test]
fn a_vm_inside_async_code_says_that_it_cannot_wait() {
    async fn inner() -> f64 {
        let error = vm().run(c"=inner", b"echo(1, 'x')").unwrap_err();
        assert!(error.contains("a thread of its own"), "{error}");
        1.0
    }
    let mut vm = vm();
    vm.offer_async(c"inner", inner).unwrap();
    assert_eq!(run_in(&mut vm, "assert(inner() == 1)").1, Ok(()));
}

#[test]
fn the_text_of_an_error_changes_nothing_for_the_next_script() {
    let mut vm = vm();
    let source =
        "error(setmetatable({}, { __tostring = function() note, tostring = nil return 'no' end }))";
    assert_eq!(run_in(&mut vm, source).1.unwrap_err(), "no");
    assert_eq!(run_in(&mut vm, "note('next')"), ("next".into(), Ok(())));
}

#[test]
fn a_text_stays_as_long_as_its_call() {
    let source = "
        local function text(n) return string.rep(tostring(n), 100000) end
        task.spawn(function() note(tostring(echo(20, text(1)) == text(1))) end)
        local before, most = gcinfo(), 0
        for n = 10, 400 do
            local call = task.spawn(echo, 1000, text(n))
            if n % 2 == 0 then task.wait() end
            coroutine.close(call)
            most = math.max(most, gcinfo())
        end
        -- All of them together take 100,000.
        note(tostring(most - before < 10000))";
    assert_eq!(notes(source), "true true");
}

/// The loop has no chance to tidy up, because the script does not wait after the call.
fn check_texts_are_let_go(call: &str) {
    async fn two(_: &str, _: f64) {}
    let mut vm = vm();
    vm.offer_async(c"two", two).unwrap();
    let source = format!(
        "local function text() return string.rep('x', 10000000) end
        {call}
        -- Enough for Luau to collect garbage a few times.
        for i = 1, 40000 do local _ = string.rep('x', 1000) .. i end
        note(if gcinfo() < 9000 then 'little' else `{{gcinfo()}} KB`)"
    );
    assert_eq!(run_in(&mut vm, &source), ("little".into(), Ok(())));
}

#[test]
fn a_call_that_is_closed_lets_go_of_its_texts() {
    check_texts_are_let_go("coroutine.close(task.spawn(echo, 1000, text()))");
}

#[test]
fn a_call_with_a_wrong_argument_lets_go_of_its_texts() {
    check_texts_are_let_go("assert(not pcall(two, text(), 'no number'))");
}

/// The future of a call can still use its texts when it is dropped.
#[test]
fn a_call_that_is_cancelled_is_dropped_at_once() {
    struct Notes<'call>(&'call str);
    impl Drop for Notes<'_> {
        fn drop(&mut self) {
            NOTES.with_borrow_mut(|notes| notes.push(self.0.to_owned()));
        }
    }
    async fn hold(text: &str) {
        let _notes = Notes(text);
        pending::<()>().await;
    }
    let mut vm = vm();
    vm.offer_async(c"hold", hold).unwrap();
    let source = "
        local call = task.spawn(hold, 'clo' .. 'sed')
        task.wait()
        coroutine.close(call)
        note('then')
        task.spawn(hold, 'at the' .. ' end')";
    vm.limit(Limits {
        time: Some(Duration::from_secs(1)),
        memory: None,
    });
    assert_eq!(run_in(&mut vm, source).0, "closed then at the end");
}

#[test]
fn coroutines_that_ended_before_their_turn_are_not_kept() {
    let source = "
        -- That there were many once must not matter.
        local many = {}
        for i = 1, 5000 do many[i] = task.delay(60, function() end) end
        for _, one in many do coroutine.close(one) end
        many = nil
        -- And that many wait for a call.
        local calls = {}
        for i = 1, 6000 do calls[i] = task.spawn(never) end
        local before, most = gcinfo(), 0
        for i = 1, 5000 do
            local delayed = task.delay(60, function() end, string.rep('x', 10000) .. i)
            assert(coroutine.resume(delayed))
            if i > 4000 then task.deferSelf() end
            most = math.max(most, gcinfo())
        end
        for _, one in calls do coroutine.close(one) end
        note(if most - before < 15000 then 'little' else `{most - before} KB`)";
    assert_eq!(notes(source), "little");
}

#[test]
fn the_limit_of_the_time_ends_what_waits_and_what_runs() {
    let mut vm = vm();
    let start = Instant::now();
    for (source, place) in [
        ("task.wait(60)", ""),
        ("never()", ""),
        ("task.delay(60, note, 'never')", ""),
        ("task.spawn(never) while true do pcall(task.wait) end", ""),
        (
            "task.delay(0, function() while true do pcall(error) end end)",
            "main.luau:1: ",
        ),
        (
            "while true do task.spawn(function() while true do pcall(error) end end) end",
            "main.luau:1: ",
        ),
        (
            "coroutine.finally(coroutine.running(), function() note('never') end) while true do end",
            "main.luau:1: ",
        ),
    ] {
        vm.limit(Limits {
            time: Some(Duration::from_millis(50)),
            memory: None,
        });
        let (notes, result) = run_in(&mut vm, source);
        vm.limit(Limits::default());
        let error = result.unwrap_err();
        assert!(
            error.ends_with("the script takes longer than its limit of 50ms"),
            "{source}: {error}"
        );
        assert!(error.starts_with(place), "{source}: {error}");
        assert_eq!(notes, "", "{source}");
        assert_eq!(
            run_in(&mut vm, "task.wait() note(running())"),
            ("0".into(), Ok(()))
        );
    }
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn the_limit_of_the_memory_names_the_line_of_the_task() {
    let mut vm = vm();
    vm.limit(Limits {
        time: None,
        memory: Some(4 << 20),
    });
    let source = "
        task.delay(0, function()
            local all = {}
            while true do pcall(table.insert, all, string.rep('x', 1000) .. #all) end
        end)
        never()";
    let error = run_in(&mut vm, source).1.unwrap_err();
    assert_eq!(
        error,
        "main.luau:4: the script needs more memory than its limit of 4 MiB"
    );
    let source = "for i = 1, 20000 do task.spawn(function(...) task.wait() end, string.rep('x', 1000) .. i) task.wait() end note('done')";
    assert_eq!(run_in(&mut vm, source), ("done".into(), Ok(())));
}

#[test]
fn a_limit_also_ends_what_shows_an_error() {
    let mut vm = vm();
    vm.limit(Limits {
        memory: Some(4 << 20),
        ..Limits::default()
    });
    let start = Instant::now();
    let source = "
        task.delay(60, note, 'never')
        local function show() return string.rep('x', 8000000) end
        task.spawn(error, setmetatable({}, { __tostring = show }))
        task.wait(60)";
    let error = run_in(&mut vm, source).1.unwrap_err();
    assert!(
        error.ends_with("the script needs more memory than its limit of 4 MiB"),
        "{error}"
    );
    assert!(error.starts_with("main.luau:3: "), "{error}");
    assert!(start.elapsed() < Duration::from_secs(30));
}

/// As in Lute, and as for any other coroutine.
#[test]
fn coroutine_resume_returns_the_error_of_the_script() {
    let source = "
        task.defer(function(script)
            note(tostring(select(2, coroutine.resume(script))))
        end, coroutine.running())
        coroutine.yield()
        error('over')";
    assert_eq!(notes(source), "main.luau:6: over");
}

#[test]
fn a_task_can_resume_the_script_and_get_what_it_yields() {
    let source = "
        local script = coroutine.running()
        note(select(2, coroutine.resume(script)))
        task.spawn(function() note(select(2, coroutine.resume(script))) end)
        task.defer(function()
            note(tostring(select(3, coroutine.resume(script, 'given'))))
            note(coroutine.status(script))
            task.spawn(script)
        end)
        note(coroutine.yield())
        coroutine.yield('one', 'two')
        note('end')";
    assert_eq!(
        notes(source),
        "cannot resume running coroutine cannot resume normal coroutine given two suspended end"
    );
}

#[test]
fn what_shows_an_error_can_leave_something_for_its_end() {
    let source = "
        task.spawn(error, setmetatable({}, { __tostring = function()
            coroutine.finally(coroutine.running(), function(how) note(how) task.wait() note('waited') end)
            return 'shown'
        end }))
        note('goes on')";
    let (notes, _) = failure(source);
    assert_eq!(notes, "!shown goes on finished waited");
}

#[test]
fn errors_that_leave_errors_when_they_are_shown_do_not_fill_the_stack() {
    let source = "
        local left = 1000
        local again
        again = setmetatable({}, { __tostring = function()
            coroutine.finally(coroutine.running(), function()
                left -= 1
                if left > 0 then error(again) end
            end)
            return 'again'
        end })
        task.spawn(error, again)";
    let (notes, _) = failure(source);
    assert_eq!(notes.split(' ').count(), 1000);
}

#[test]
fn an_error_of_what_the_script_leaves_for_its_end_is_told_too() {
    let source = "
        coroutine.finally(coroutine.running(), function()
            coroutine.finally(coroutine.running(), function() note('last') error('third', 0) end)
            error('second', 0)
        end)
        error('first', 0)";
    assert_eq!(
        failure(source),
        ("!first !second last !third".into(), TASK_FAILED.into())
    );
}

#[test]
fn a_task_can_close_the_script_and_its_cleanup() {
    let source = "
        coroutine.finally(coroutine.running(), note)
        task.defer(function(script)
            assert(coroutine.close(script))
            note(coroutine.status(script))
        end, coroutine.running())
        task.wait(60)";
    assert_eq!(notes(source), "cancelled dead");
    let source = "
        local cleanup
        coroutine.finally(coroutine.running(), function()
            cleanup = coroutine.running()
            task.wait(60)
        end)
        task.delay(0.01, function() assert(coroutine.close(cleanup)) note('closed') end)";
    assert_eq!(notes(source), "closed");
}

#[test]
fn what_shows_the_error_of_the_script_can_leave_something_for_its_end() {
    let source = "
        task.defer(note, 'other')
        error(setmetatable({}, { __tostring = function()
            coroutine.finally(coroutine.running(), function(how)
                note(how)
                task.wait()
                note('waited')
            end)
            return 'shown'
        end }))";
    let (notes, error) = failure(source);
    assert_eq!(notes, "!shown other finished waited");
    assert_eq!(error, TASK_FAILED);
}

#[test]
fn what_ends_before_its_turn_lets_go_of_its_arguments() {
    let mut vm = vm();
    vm.limit(Limits {
        memory: Some(8 << 20),
        ..Limits::default()
    });
    let source = "
        for i = 1, 60 do
            local text = string.rep(tostring(i), 200000)
            local delayed = task.delay(60, function() end, text)
            assert(coroutine.resume(delayed))
            local wrapped = coroutine.wrap(function(text)
                task.delay(60, coroutine.running(), text)
                error('failed')
            end)
            assert(not pcall(wrapped, text))
            task.spawn(function(text)
                task.delay(60, coroutine.running(), text)
            end, text)
        end
        note('done')";
    assert_eq!(run_in(&mut vm, source), ("done".into(), Ok(())));
}

#[test]
fn a_script_that_ended_well_does_not_fail_when_it_is_resumed_again() {
    let source = "
        task.defer(function(script) note(select(2, coroutine.resume(script))) end, coroutine.running())";
    assert_eq!(notes(source), "cannot resume dead coroutine");
}

/// Valgrind sees what leaks, and what is used after it was freed.
#[test]
fn running_out_of_memory_leaves_the_vm_in_order() {
    let mut vm = with_functions(Vm::without_native_code().unwrap());
    vm.offer(c"refuse_after", |allocations: u32| {
        ALLOCATIONS_LEFT.set(Some(allocations));
    })
    .unwrap();
    let mut refused = 0;
    for allocations in 0..60 {
        let source = format!(
            "local text = string.rep('x', 2000)
            local function start(n)
                coroutine.finally(task.delay(0.01, type, n), function() end)
                task.spawn(function(...) task.wait() echo(5, ...) end, text .. n)
                task.defer(function(...) echo(1, ...) end, text .. n, nil)
                task.wait()
            end
            start(1)
            refuse_after({allocations})
            for n = 2, 50 do start(n) end
            error('over')"
        );
        let (notes, result) = run_in(&mut vm, &source);
        ALLOCATIONS_LEFT.set(None);
        let error = result.unwrap_err();
        refused += u32::from(error == "not enough memory" || notes.contains("!not enough memory"));
        run_in(&mut vm, "task.wait() note(echo(0, 'x'))").1.unwrap();
    }
    assert!(refused > 40, "{refused}");
}

#[test]
fn a_finalizer_that_raises_an_equal_error_is_told_too() {
    let source = "
        task.spawn(function()
            coroutine.finally(coroutine.running(), function() error('same', 0) end)
            error('same', 0)
        end)";
    assert_eq!(failure(source).0, "!same !same");
}

#[test]
fn what_shows_an_error_cannot_take_away_the_finalizers() {
    let source = "
        task.spawn(function()
            local me = coroutine.running()
            coroutine.finally(me, function(how) note(how) end)
            error(setmetatable({}, { __tostring = function() coroutine.close(me) return 'closes' end }))
        end)";
    assert_eq!(failure(source).0, "!closes error");
}

#[test]
fn a_coroutine_with_too_many_results_for_its_finalizers_has_ended() {
    // Luau's stack has room for 8000 values, and the finalizers need a few more than the results.
    let source = "
        local many = table.create(7990, 1)
        local ended = task.spawn(function()
            coroutine.finally(coroutine.running(), note)
            return table.unpack(many)
        end)
        note(coroutine.status(ended))";
    assert_eq!(
        failure(source).0,
        "!too many results to invoke finalizer dead"
    );
}

/// `debug.info` gives a script each function that is running below its own.
#[test]
fn a_script_can_do_no_harm_with_functions_that_run_below_it() {
    let source = "
        local function call_all()
            local count = 0
            for level = 1, 100 do
                local known, runs = debug.info(level, 'f'), debug.info(level, 's')
                if not known then break end
                if runs == '[C]' then
                    count += 1
                    for _, arguments in { {}, { 1, 2, 3, 4, 5 }, { coroutine.running(), {}, 1, 1 }, { task.spawn(task.wait, 0.01) } } do
                        pcall(known, table.unpack(arguments))
                    end
                end
            end
            return count
        end
        local closed = coroutine.create(function() end)
        coroutine.finally(closed, function()
            for level = 1, 100 do
                local known = debug.info(level, 'f')
                if not known then break end
                if debug.info(level, 's') == '[C]' then note(tostring(known == coroutine.close)) end
            end
        end)
        coroutine.close(closed)
        task.spawn(function()
            coroutine.finally(coroutine.running(), function() note(`finalizer {call_all()}`) end)
            error(setmetatable({}, { __tostring = function() note(`shows {call_all()}`) return 'shown' end }))
        end)
        coroutine.finally(coroutine.running(), function() note(`last {call_all()}`) end)
        task.defer(coroutine.running())
        coroutine.yield()
        error(setmetatable({}, { __tostring = function() note(`ends {call_all()}`) return 'over' end }))";
    assert_eq!(
        failure(source),
        (
            "true shows 1 !shown finalizer 1 ends 1 !over last 1".into(),
            TASK_FAILED.into()
        )
    );
}

#[test]
fn an_error_can_show_the_stack() {
    let mut vm = vm();
    vm.show_stack();
    let source = "
        local function fails(depth) if depth > 0 then fails(depth - 1) end error('no', 0) end
        task.spawn(function() task.wait() fails(1) end)
        task.wait(0.01)
        fails(30)";
    let (notes, result) = run_in(&mut vm, source);
    let line = "main.luau:2 function fails\n";
    let short = format!("stacktrace:\n[C] function error\n{line}{line}main.luau:3\n");
    assert_eq!(notes, format!("!no\n{short}"));
    let long = format!(
        "no\nstacktrace:\n[C] function error\n{}... (+13 frames)\n{}main.luau:5\n",
        line.repeat(9),
        line.repeat(9)
    );
    assert_eq!(result.unwrap_err(), long);
    // As in Luau, however long a name is.
    let name = "x".repeat(10_000);
    let source = format!("local function {name}() error('no', 0) end {name}()");
    let error = run_in(&mut vm, &source).1.unwrap_err();
    assert_eq!(error.len(), "no\nstacktrace:\n".len() + 4095);
    // Here the line about the skipped functions goes over the limit.
    let name = "x".repeat(430);
    let source = format!(
        "local function {name}(depth) if depth > 0 then {name}(depth - 1) end error('no', 0) end {name}(30)"
    );
    let error = run_in(&mut vm, &source).1.unwrap_err();
    assert_eq!(error.len(), "no\nstacktrace:\n".len() + 4095);
}
