//! Waiting, where the features do not show it from outside.

use std::{
    cell::{Cell, RefCell},
    ffi::c_int,
    future::pending,
    io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use luau_sys::{
    LUA_REGISTRYINDEX, lua_State, lua_rawgetfield, lua_rawgeti, lua_settop, lua_toboolean,
    lua_unref,
};
use tokio::time::sleep;

use crate::{
    Coded, Error, Everything, Files, Module, Object, Returned, State, StopHandle, Vm,
    hash_functions,
    limits::Limits,
    request_functions, task_functions,
    tests::{ALLOCATIONS_LEFT, PanicsWhenDropped, memory_limit},
    time_functions,
};

thread_local! {
    static NOTES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static RUNNING: Cell<usize> = const { Cell::new(0) };
    static MAY_END: Cell<bool> = const { Cell::new(false) };
    static HANDLE: Cell<Option<StopHandle>> = const { Cell::new(None) };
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

/// Until the script calls `let_go`.
async fn wait_until_let_go() -> String {
    let _running = Running::new();
    while !MAY_END.get() {
        tokio::task::yield_now().await;
    }
    "held".to_owned()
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
const CRYPTO: Module = Module {
    name: c"@neoc/crypto",
    functions: hash_functions,
    ..TASK
};
const REQUESTS: Module = Module {
    name: c"@neoc/requests",
    functions: request_functions,
    ..TASK
};
const MODULES: &[Module] = &[TASK, TIME, CRYPTO, REQUESTS];

/// Files that wait or yield, and what is in them. One of them is resumed several times after that.
const WAITING_FILES: [(&str, &str); 4] = [
    ("/shop/waits.luau", "task.wait()"),
    (
        "/shop/escapes.luau",
        "task.defer(function(me)
            task.defer(me)
            task.spawn(me)
            note(select(2, coroutine.resume(me)))
        end, coroutine.running())
        task.wait()",
    ),
    (
        "/shop/yields.luau",
        "task.defer(coroutine.resume, coroutine.running()) coroutine.yield()",
    ),
    ("/shop/delays.luau", "task.delay(0.3, note, 'too late')"),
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

pub(crate) fn vm() -> Vm {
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
    vm.register(c"collect", |state| {
        state.collect();
        state.return_nothing()
    })
    .unwrap();
    vm.offer(c"running", || RUNNING.get()).unwrap();
    vm.offer_async(c"echo", echo).unwrap();
    MAY_END.set(false);
    vm.offer_async(c"wait_until_let_go", wait_until_let_go)
        .unwrap();
    vm.offer(c"let_go", || MAY_END.set(true)).unwrap();
    vm.offer_async(c"never", never).unwrap();
    vm.offer_async(c"fail", fail).unwrap();
    vm.offer_async(c"panics", panics).unwrap();
    vm.offer_async(c"increment", async |count: u64| count + 1)
        .unwrap();
    vm
}

/// The notes of the script, with the errors of its tasks behind a `!`, one after the other, and how it ended.
pub(crate) fn run_in(vm: &mut Vm, source: &str) -> (String, Result<(), Error>) {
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

/// The same with the error of the script, which is empty if it did not fail.
fn failure(source: &str) -> (String, String) {
    let (notes, result) = run_in(&mut vm(), source);
    (notes, result.err().unwrap_or_default())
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

/// As in Lute: the coroutine does not go on, but the script does until all of it is over.
#[test]
fn closing_a_coroutine_ends_nothing_that_it_waits_for() {
    let start = Instant::now();
    let source = "
        local closed = {
            task.spawn(wait_until_let_go),
            task.spawn(function() task.wait(0.1) note('never') end),
            task.delay(0.1, note, 'never'),
            task.defer(note, 'never'),
        }
        for _, waits in closed do
            coroutine.finally(waits, note)
            assert(coroutine.close(waits))
            assert(coroutine.status(waits) == 'dead')
        end
        task.wait()
        note(running())
        let_go()";
    assert_eq!(notes(source), "cancelled cancelled cancelled cancelled 1");
    assert!(start.elapsed() >= Duration::from_millis(100));
}

#[test]
fn a_script_that_fails_goes_on_with_its_tasks() {
    let source = "
        task.spawn(function()
            coroutine.finally(coroutine.running(), function() note('cleans') end)
            task.wait(0.01)
        end)
        task.delay(0.03, note, 'last')
        ";
    let mut vm = vm();
    for end in ["error('over')", "task.deferSelf() error('over')"] {
        assert_eq!(
            run_in(&mut vm, &format!("{source}{end}")),
            ("!main.luau:7: over cleans last".into(), Ok(()))
        );
        assert_eq!(run_in(&mut vm, "note('next')"), ("next".into(), Ok(())));
    }
}

/// As in Lute, which does not ask `__tostring` either.
#[test]
fn only_texts_and_numbers_show_what_failed() {
    let source = "
        local shows = setmetatable({}, { __tostring = function() note('asked') return 'own' end })
        for _, error_value in { 'text', 5, shows, {}, true } do task.spawn(error, error_value, 0) end
        task.spawn(error)";
    assert_eq!(failure(source).0, "!text !5 ! ! ! !");
}

/// Its tasks can go on for long.
#[test]
fn nothing_keeps_what_a_failed_script_had() {
    let mut vm = vm();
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
        task.resume(coroutine.create(error), 'own')
        note('last')";
    assert_eq!(
        failure(source),
        ("!first second !third !rain !own last".into(), "".into())
    );
    // That of the script too. Only if nothing is left to do, it is the result.
    let source = "task.spawn(error, 'first') task.delay(0.01, note, 'goes on') error('ends', 0)";
    assert_eq!(failure(source), ("!first !ends goes on".into(), "".into()));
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
            ("!ends goes on other waited".into(), "".into())
        );
    }
    let source = "
        local function clean() task.spawn(note, 'cleans') task.spawn(error, 'badly', 0) note('up') end
        coroutine.finally(coroutine.running(), clean)
        error('ends', 0)";
    assert_eq!(
        failure(source),
        ("!ends cleans !badly up".into(), "".into())
    );
    // The next script starts afresh.
    let mut vm = vm();
    assert_eq!(run_in(&mut vm, "error('lost', 0)").1.unwrap_err(), "lost");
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
        ("!main.luau:4: no error:main.luau:4: no".into(), "".into())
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
            "!no !main.luau:8: 5 !worse !1 !2 !nan ! open cleaned up".into(),
            "".into()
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
    assert_eq!(failure(source).0, "! ! !nan !");
    let source =
        "coroutine.finally(coroutine.running(), function() task.wait() error('late', 0) end)";
    assert_eq!(failure(source), ("".into(), "late".into()));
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

/// As in Lute: the coroutine goes on early, and once more when the wait is over.
#[test]
fn something_else_can_resume_a_coroutine_that_waits() {
    for (wait, result) in [
        ("task.wait(0.02)", "number"),
        ("echo(20, 'x')", "string"),
        ("task.deferSelf()", "nil"),
    ] {
        for resume in ["task.spawn", "task.resume", "coroutine.resume"] {
            let source = format!(
                "local waits = task.spawn(function()
                    note({wait} or 'nothing')
                    note(type((coroutine.yield())))
                    note('end')
                end)
                {resume}(waits, 'early')
                assert(coroutine.status(waits) == 'suspended')"
            );
            assert_eq!(notes(&source), format!("early {result} end"), "{source}");
        }
    }
    // It is in another call then, which returns the result of the first one. Its own comes when the coroutine has ended.
    let source = "
        local waits = task.spawn(function() note(echo(10, 'first')) note(wait_until_let_go()) let_go() end)
        coroutine.resume(waits, 'early')";
    assert_eq!(notes(source), "early first");
    // One that gets a turn while it runs already, and one that has two.
    let source = "
        local twice = task.defer(function() note('once') coroutine.yield() note('twice') end)
        task.defer(twice)
        task.defer(coroutine.running())
        note('runs')";
    assert_eq!(failure(source).0, "runs once twice");
}

/// As in Lute, a wait that is over comes before the next turn, not after all that have theirs already.
#[test]
fn what_has_waited_gets_its_values_before_the_next_turn() {
    let source = "
        local waits = task.defer(function() note(tostring(task.wait())) end)
        task.defer(function() task.defer(waits, 'early') end)";
    assert_eq!(notes(source), "early");
}

/// As in Lute, where a timer that has run out is something left to do until after the next turn.
#[test]
fn an_error_right_after_a_wait_for_a_time_does_not_count() {
    let mut vm = vm();
    for (source, is_ignored) in [
        ("task.wait() error('no', 0)", true),
        (
            "task.defer(function() task.wait() error('no', 0) end) task.defer(note, 'other')",
            false,
        ),
        ("task.wait() task.deferSelf() error('no', 0)", false),
        // Both timers count from the start of the same turn, so they run out together.
        (
            "task.delay(0.02, function() end)
            local start = os.clock()
            while os.clock() - start < 0.03 do end
            task.wait(0.02) error('no', 0)",
            false,
        ),
        ("error('no', 0)", false),
    ] {
        assert_eq!(run_in(&mut vm, source).1.unwrap_err(), "no", "{source}");
        assert_eq!(vm.is_last_error_ignored(), is_ignored, "{source}");
    }
}

/// Also if something else runs for its end.
#[test]
fn a_coroutine_is_returned_as_it_was_given() {
    for last in ["", "task.wait() note('waited')", "error('no', 0)"] {
        let source = format!(
            "local function work() coroutine.finally(coroutine.running(), function() {last} end) end
            for _, start in {{ task.spawn, task.resume, task.defer }} do
                local given = coroutine.create(work)
                assert(start(given) == given)
            end
            note('same')"
        );
        assert!(failure(&source).0.contains("same"), "{last}");
    }
}

/// It was closed in the call, and runs another function now.
#[test]
fn a_result_comes_to_what_the_coroutine_does_by_then() {
    let source = "
        local waits = task.spawn(echo, 20, 'result')
        coroutine.close(waits)
        task.defer(waits, function()
            note(tostring((coroutine.yield())))
            note(coroutine.yield())
        end)
        coroutine.resume(waits)";
    assert_eq!(notes(source), "nil result");
}

/// Also if no coroutine waits for an async function.
#[test]
fn what_an_async_function_has_spawned_goes_on() {
    let mut vm = vm();
    vm.offer_async(c"spawn_one", async || {
        drop(tokio::task::spawn_local(async { MAY_END.set(true) }));
    })
    .unwrap();
    vm.offer(c"has_ended", || MAY_END.get()).unwrap();
    let source = "spawn_one() for _ = 1, 100 do task.deferSelf() if has_ended() then return end end error('never')";
    assert_eq!(run_in(&mut vm, source), (String::new(), Ok(())));
}

/// It names the line that waits. A coroutine that is closed has none.
#[test]
fn a_result_over_the_limit_ends_the_script_at_once() {
    let mut vm = vm();
    vm.offer_async(c"large", async || "x".repeat(8 << 20))
        .unwrap();
    vm.limit(Limits {
        memory: Some(4 << 20),
        ..Limits::default()
    });
    let source = "\ntask.spawn(function() large() end)";
    let error = run_in(&mut vm, source).1.unwrap_err();
    assert!(error.starts_with("main.luau:2: the script"), "{error}");
    let source = "coroutine.close(task.spawn(large)) task.wait(3600)";
    let error = run_in(&mut vm, source).1.unwrap_err();
    assert_eq!(
        error,
        "the script needs more memory than its limit of 4 MiB"
    );
}

/// Whichever step fails while several can go on.
#[test]
fn a_script_without_memory_leaves_nothing_behind() {
    let mut vm = vm();
    vm.offer(c"refuse_after", |allocations: u32| {
        ALLOCATIONS_LEFT.set(Some(allocations));
    })
    .unwrap();
    vm.offer(c"hold", || Object::new(Running::new())).unwrap();
    for allocations in 0..30 {
        NOTES.take();
        let source = format!(
            "local task = require('@neoc/task')
            local function start()
                local held = hold()
                return task.spawn(function() echo(0, 'x') return held end)
            end
            for _ = 1, 3 do coroutine.close(start()) start() end
            refuse_after({allocations})"
        );
        let _ = vm.run(c"@main.luau", source.as_bytes());
        ALLOCATIONS_LEFT.set(None);
        vm.run(c"@main.luau", b"collect() collect()").unwrap();
        assert_eq!(RUNNING.get(), 0, "{allocations}");
    }
}

#[test]
fn an_error_of_an_async_call_names_the_line_that_waits() {
    let source = "note(tostring(select(2, pcall(function()
            fail('rain')
        end))))
        fail('snow')";
    assert_eq!(
        failure(source),
        ("main.luau:2: rain".into(), "main.luau:4: snow".into())
    );
}

/// As in Lute, where an error is the only thing that a closed coroutine still gets a turn for.
#[test]
fn an_error_of_a_call_is_told_also_if_its_coroutine_was_closed() {
    let source = "coroutine.close(task.spawn(fail, 'rain'))";
    assert_eq!(failure(source), ("".into(), "rain".into()));
    let mut vm = vm();
    vm.offer(c"is_told", || NOTES.with_borrow(|notes| !notes.is_empty()))
        .unwrap();
    let source = format!("{source} repeat task.wait() until is_told() note('last')");
    assert_eq!(run_in(&mut vm, &source), ("!rain last".into(), Ok(())));
}

/// The error of its call is raised where it is, and not in the call that it was in.
#[test]
fn a_call_can_fail_after_something_else_has_resumed_its_coroutine() {
    let source = "
        local waits = task.spawn(function()
            note(fail('rain') or 'nothing')
            local ok, problem = pcall(coroutine.yield)
            note(tostring(ok) .. problem.message)
        end)
        coroutine.resume(waits, 'early')";
    assert_eq!(notes(source), "early falserain");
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
        why(task.spawn)
        why(task.delay, 1)
        why(task.delay, 1, 'soon')
        why(task.resume, print)
        why(task.delay, 'soon', print)
        why(task.delay, {}, print)
        why(task.wait, newproxy())
        why(task.deferSelf, 1)
        why(table.sort, { 2, 1 }, function() task.wait() end)
        why(function() return setmetatable({}, { __index = function() echo(1, 'x') end }).x end)";
    let waits_here = "attempt to yield across metamethod/C-call boundary";
    let expected = [
        "cannot resume thread with status dead",
        "cannot resume thread with status running",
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
    // The last two still have their turn, which is an error of the script or is told, depending on which is over first.
    assert!(failure(source).0.starts_with(&expected.join(" ")));
}

/// As in Lute: a turn without arguments does nothing to one that has returned or was closed. With arguments it is an error, and the coroutine is one that has failed from then on. For such a one, every turn is an error.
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
            assert_eq!(failure(&source), (expected, "".into()), "{source}");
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
        (format!("open {FAILED}"), FAILED[1..].into())
    );
    // As many as Lute takes. It counts as suspended with them, and closing takes them away.
    let source = "
        local ended = task.spawn(function() end)
        task.defer(ended, table.unpack(table.create(7998, 1)))
        note(coroutine.status(ended))
        coroutine.close(ended)";
    assert_eq!(failure(source), ("suspended".to_owned(), "".into()));
    let start = Instant::now();
    notes("task.delay(0.05, task.spawn(function() end))");
    assert!(start.elapsed() >= Duration::from_millis(50));
}

/// The finalizer runs while its coroutine still has a turn, and adds another. Neither does anything once the coroutine has ended.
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

/// But they stay on its stack, as in Lute, so that it counts as suspended.
#[test]
fn a_coroutine_with_too_many_results_for_who_resumes_it_has_ended() {
    let source = "
        local function many() return table.unpack(table.create(7999, 1)) end
        local function check(ends, call)
            note((string.gsub(select(2, pcall(call, ends)), '^.*: ', '')))
            note(coroutine.status(ends))
        end
        check(coroutine.create(many), coroutine.resume)
        local wrapped
        local call = coroutine.wrap(function() wrapped = coroutine.running() coroutine.yield() return 1, many() end)
        call()
        check(wrapped, call)";
    assert_eq!(
        notes(source),
        "too many results to resume suspended too many results to resume suspended"
    );
}

#[test]
fn odd_times_are_no_time_or_a_very_long_one() {
    let source = "
        for _, time in { -1, 0/0, -math.huge, 'soon', true, {} } do assert(task.wait(time) < 10) end
        local waits = task.spawn(function() task.wait(math.huge) end)
        task.wait(0.01)
        note(coroutine.status(waits))
        string.rep('x', 5e6)";
    // Only a limit ends a script that still waits.
    let mut vm = vm();
    vm.limit(Limits {
        memory: Some(4 << 20),
        ..Limits::default()
    });
    let (notes, result) = run_in(&mut vm, source);
    assert_eq!(notes, "suspended");
    let error = result.unwrap_err();
    assert!(error.contains("more memory than its limit"), "{error}");
}

/// Lute has whole milliseconds, so less than one is no time, and does not change the order of two tasks.
#[test]
fn a_time_has_whole_milliseconds() {
    for (seconds, expected) in [
        (0.000_999, 0),
        (0.001, 1),
        (0.001_999, 1),
        (-1.0, 0),
        (f64::NAN, 0),
        (f64::INFINITY, 1_000_000_000_000),
    ] {
        let expected = Duration::from_millis(expected);
        assert_eq!(super::clamped_duration(seconds), expected, "{seconds}");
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

/// In Lute a hash function is a light userdata, which `wait` takes for no time. Ours is no light one, and does the same.
#[test]
fn a_hash_function_is_no_time() {
    let source = "
        local md5 = require('@neoc/crypto').hash_of_name('md5')
        assert(task.wait(md5) < 10)
        note((select(2, pcall(task.delay, md5, print))))";
    let expected = "invalid type userdata passed into task.delay";
    assert_eq!(notes(source), expected);
}

#[test]
fn a_hash_function_is_always_the_same_value_and_nothing_else_is_one() {
    let source = "
        local crypto = require('@neoc/crypto')
        local md5 = crypto.hash_of_name('md5')
        assert(crypto.name_of_hash(md5) == 'md5' and crypto.hash_of_name('md5') == md5)
        assert(crypto.hash_of_name('sha1') ~= md5)
        assert(crypto.hash_of_name('md6') == nil and crypto.name_of_hash(newproxy()) == nil)
        assert(crypto.hash_of_name() == nil and crypto.hash_of_name(nil) == nil and crypto.hash_of_name(false) == nil)
        note('checked')";
    assert_eq!(notes(source), "checked");
}

/// As in Lute, which refuses it, and lets it go on all the same.
#[test]
fn a_module_that_waits_is_refused_and_goes_on() {
    for name in ["waits", "yields"] {
        let source = format!("note(select(2, pcall(require, './{name}')))");
        let notes = notes(&source);
        assert!(notes.starts_with("module can not yield\n"), "{notes}");
        assert!(notes.ends_with(" went on"), "{notes}");
    }
    let (notes, error) = failure("pcall(require, './escapes')");
    let late = "!cannot resume non-suspended coroutine";
    assert_eq!(
        notes,
        format!("went on attempt to call a number value {late}")
    );
    assert_eq!(error, "cannot resume non-suspended coroutine");
}

#[test]
fn tasks_inside_each_other_end_in_an_error_and_not_in_a_crash() {
    let source = "local function again() task.spawn(again) end again()";
    assert!(failure(source).0.contains("stack overflow"));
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
        assert_eq!(failure(&source), (expected.into(), "".into()));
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
            coroutine.finally(coroutine.running(), function() cleans_up = coroutine.running() task.wait(0.05) end)
            error('lost')
        end)
        coroutine.close(cleans_up)
        note('closed')";
    assert_eq!(
        failure(source),
        ("!main.luau:5: lost closed".into(), "".into())
    );
}

/// It has its turn all the same, which changes nothing if it has ended without a result.
#[test]
fn a_coroutine_that_something_else_resumed_can_go_on_and_wait() {
    let source = "
        local function work() note('ran') task.wait() note('end') end
        assert(coroutine.resume(task.delay(0.05, work)))
        local asks = task.defer(function() coroutine.yield() note('asks') end)
        coroutine.resume(asks)";
    assert_eq!(failure(source), ("ran asks end".into(), "".into()));
}

#[test]
fn what_a_task_yields_goes_nowhere() {
    let source = "
        local many = table.create(3900, 1)
        local asks = task.spawn(function() note(tostring(select('#', coroutine.yield(table.unpack(many))))) end)
        task.defer(asks, table.unpack(many))";
    assert_eq!(notes(source), "3900");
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

/// Also if its coroutine is closed or goes on before.
#[test]
fn a_text_stays_as_long_as_its_call() {
    let mut vm = vm();
    vm.offer_async(c"keep", async |text: &str| {
        sleep(Duration::from_millis(20)).await;
        let first = text.as_bytes()[0];
        assert!(text.bytes().all(|byte| byte == first));
        NOTES.with_borrow_mut(|notes| notes.push(format!("{}{}", &text[..1], text.len())));
    })
    .unwrap();
    let source = "
        local function start(n) return task.spawn(function() keep(string.rep(n, 100000)) end) end
        start('1')
        coroutine.close(start('2'))
        coroutine.resume(start('3'))
        collect()
        for n = 1, 100 do local _ = string.rep('x', 100000) .. n end";
    assert_eq!(
        run_in(&mut vm, source),
        ("1100000 2100000 3100000".into(), Ok(()))
    );
}

#[test]
fn an_async_call_keeps_the_texts_of_a_table_that_changes_meanwhile() {
    async fn joined(texts: Vec<&str>, bytes: Vec<&[u8]>, separator: Option<&str>) -> String {
        sleep(Duration::from_millis(20)).await;
        let bytes = bytes
            .into_iter()
            .map(|bytes| str::from_utf8(bytes).unwrap());
        let all: Vec<_> = texts.into_iter().chain(bytes).collect();
        all.join(separator.unwrap_or(" "))
    }
    let mut vm = vm();
    vm.offer_async(c"joined", joined).unwrap();
    let source = "
        local function text(n) return string.rep('x', 1000) .. n end
        local texts, bytes = { text(1) }, { text(2) }
        task.spawn(function() note(tostring(joined(texts, bytes) == text(1) .. ' ' .. text(2))) end)
        table.clear(texts)
        bytes[1] = 'other'
        -- Enough for Luau to collect garbage a few times.
        for i = 1, 40000 do local _ = string.rep('x', 1000) .. i end
        note(joined({ 'a', 'b' }, {}, '-'))
        note(select(2, pcall(joined, { 1 }, {})))";
    assert_eq!(
        run_in(&mut vm, source),
        (
            "true a-b invalid argument #1 to 'joined' (string expected at 1, got number)".into(),
            Ok(())
        )
    );
}

#[test]
fn the_texts_that_a_call_keeps_take_no_more_memory_than_there_are() {
    async fn wait(_: Vec<&str>) {
        sleep(Duration::from_millis(20)).await;
    }
    let mut vm = vm();
    vm.offer_async(c"wait", wait).unwrap();
    // A table with room for a million texts takes 16 MiB.
    vm.limit(memory_limit(64 << 20));
    let source = "
        local texts = table.create(2 ^ 20)
        for _ = 1, 8 do task.spawn(wait, texts) end
        note('kept')";
    assert_eq!(run_in(&mut vm, source), ("kept".into(), Ok(())));
}

/// The copy alone would take more than the script may have.
#[test]
fn a_list_with_something_else_in_it_is_not_copied() {
    async fn wait(_: Vec<&str>) {}
    let mut vm = vm();
    vm.offer_async(c"wait", wait).unwrap();
    vm.limit(memory_limit(24 << 20));
    let source = "
        local texts = table.create(2 ^ 20, 'pears')
        texts[1] = 5
        note(select(2, pcall(wait, texts)))
        texts[1] = 'pears'
        wait(texts)";
    let (noted, result) = run_in(&mut vm, source);
    assert_eq!(
        noted,
        "invalid argument #1 to 'wait' (string expected at 1, got number)"
    );
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("more memory than its limit")
    );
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
fn a_call_with_a_wrong_argument_lets_go_of_its_texts() {
    check_texts_are_let_go("assert(not pcall(two, text(), 'no number'))");
}

/// The future of a call can still use its texts when it is dropped.
#[test]
fn a_call_that_is_stopped_drops_its_future_before_its_texts() {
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
        string.rep('x', 5e6)";
    // Only a limit ends a script while a call of it still waits.
    vm.limit(Limits {
        memory: Some(4 << 20),
        ..Limits::default()
    });
    let (notes, result) = run_in(&mut vm, source);
    assert_eq!(notes, "then closed");
    assert_eq!(
        result.unwrap_err(),
        "main.luau:6: the script needs more memory than its limit of 4 MiB"
    );
}

/// From another thread, whatever the script does then.
#[test]
fn a_host_can_stop_a_script() {
    for (source, place) in [
        ("task.wait(60)", ""),
        ("never()", ""),
        ("task.spawn(never) task.wait(60)", ""),
        ("while true do pcall(error) end", "main.luau:1: "),
        ("while true do task.wait() end", ""),
        ("while true do task.wait(0.001) end", ""),
        (
            "task.spawn(function() while true do pcall(task.wait, 1) end end)",
            "",
        ),
        (
            "coroutine.finally(coroutine.running(), function() note('never') end) while true do end",
            "main.luau:1: ",
        ),
    ] {
        let mut vm = vm();
        let handle = vm.stop_handle();
        let start = Instant::now();
        let stopper = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            handle.stop();
        });
        let (notes, result) = run_in(&mut vm, source);
        stopper.join().unwrap();
        let error = result.unwrap_err();
        assert!(
            error.ends_with("the host has stopped the script"),
            "{source}: {error}"
        );
        assert!(error.starts_with(place), "{source}: {error}");
        assert_eq!(notes, "", "{source}");
        assert!(start.elapsed() < Duration::from_secs(20), "{source}");
        // For good.
        let (notes, result) = run_in(&mut vm, "note('never')");
        assert_eq!(notes, "");
        assert!(
            result
                .unwrap_err()
                .ends_with("the host has stopped the script")
        );
    }
}

/// What Luau's C code calls, it calls without one of these too.
const CALLED_BY_C_CODE: [&str; 17] = [
    // What is left for the end of a coroutine runs last-registered first, so `mark` is next when `stop` has run.
    "local c = coroutine.create(function() end) coroutine.finally(c, mark) coroutine.finally(c, stop) coroutine.resume(c)",
    "local c = coroutine.create(error) coroutine.finally(c, mark) coroutine.finally(c, stop) coroutine.resume(c)",
    "local c = coroutine.create(error) coroutine.finally(c, mark) coroutine.finally(c, stop) coroutine.close(c)",
    "local c = coroutine.create(function() end) coroutine.finally(c, mark) coroutine.finally(c, stop) task.defer(c)",
    "local c = coroutine.create(function() error('failed') end) coroutine.finally(c, mark) coroutine.finally(c, stop)
    task.defer(c)",
    "local c = coroutine.create(error) coroutine.finally(c, mark) coroutine.finally(c, stop) task.defer(coroutine.close, c)",
    "xpcall(function() stop() while true do end end, mark)",
    "xpcall(function() stop() error() end, mark)",
    "xpcall(function() xpcall(function() stop() while true do end end, mark) end, mark)",
    "table.sort({ 3, 2, 1 }, stop_then_mark)",
    "string.gsub('abc', '.', stop_then_mark)",
    "local t = setmetatable({}, { __index = mark }) stop() local _ = t.missing",
    "local t = setmetatable({}, { __newindex = mark }) stop() t.missing = 1",
    "local p = newproxy(true) getmetatable(p).__index = mark stop() local _ = p.missing",
    "local p = newproxy(true) getmetatable(p).__newindex = mark stop() p.missing = 1",
    "local p = newproxy(true) getmetatable(p).__unm = mark stop() local _ = -p",
    "local p = newproxy(true) getmetatable(p).__index = mark
    local c = coroutine.create(function() end) coroutine.finally(c, function() local _ = p.missing end) coroutine.finally(c, stop) task.defer(c)",
];

/// Each starts a function of the script that does `{change}`, which calls nothing: it must not get that far.
const FUNCTIONS_OF_THE_SCRIPT: [&str; 11] = [
    "local c = coroutine.create(function() end) coroutine.finally(c, function() {change} end) coroutine.finally(c, stop)
    coroutine.resume(c)",
    "local c = coroutine.create(stop) coroutine.finally(c, function() {change} end) coroutine.resume(c)",
    "local c = coroutine.create(stop) coroutine.finally(c, function() {change} end) task.defer(c)",
    "task.defer(stop) task.defer(function() {change} end)",
    "xpcall(function() stop() while true do end end, function() {change} end)",
    "xpcall(function() stop() error() end, function() {change} end)",
    "local t = setmetatable({}, { __index = function() {change} end }) stop() local _ = t.missing",
    "local t = setmetatable({}, { __newindex = function() {change} end }) stop() t.missing = 1",
    "local p = newproxy(true) getmetatable(p).__index = function() {change} end stop() local _ = p.missing",
    "local p = newproxy(true) getmetatable(p).__newindex = function() {change} end stop() p.missing = 1",
    "local t = setmetatable({}, { __iter = function() {change} return next, {} end }) stop() for _ in t do end",
];

thread_local! {
    static SHARED: Cell<Option<(*mut lua_State, c_int)>> = const { Cell::new(None) };
}

/// Runs a script that has a table `shared`, and returns whether anything has put `changed` into it.
fn changes_what_is_shared(vm: &mut Vm, source: &str) -> (bool, Result<(), Error>) {
    vm.register(c"keep", |state| {
        SHARED.set(Some(state.keep_first()));
        state.return_nothing()
    })
    .unwrap();
    let (_, result) = run_in(vm, &format!("local shared = {{}} keep(shared) {source}"));
    let (main, reference) = SHARED.take().unwrap();
    // SAFETY: the VM is open and idle, and nothing here raises: the text of the field is there already.
    let is_changed = unsafe {
        lua_rawgeti(main, LUA_REGISTRYINDEX, reference);
        lua_rawgetfield(main, -1, c"changed".as_ptr());
        let is_changed = lua_toboolean(main, -1) != 0;
        lua_settop(main, 0);
        lua_unref(main, reference);
        is_changed
    };
    (is_changed, result)
}

/// The same scripts with each way to change the table.
fn functions_of_the_script() -> impl Iterator<Item = String> {
    ["shared.changed = true", "rawset(shared, 'changed', true)"]
        .into_iter()
        .flat_map(|change| FUNCTIONS_OF_THE_SCRIPT.map(|source| source.replace("{change}", change)))
}

#[test]
fn no_function_of_the_script_starts_once_the_host_has_stopped_it() {
    for source in functions_of_the_script() {
        for (mode, mut vm) in vm_in_each_mode() {
            HANDLE.set(Some(vm.stop_handle()));
            offer_marks(&mut vm, |_| HANDLE.take().unwrap().stop());
            let (is_changed, result) = changes_what_is_shared(&mut vm, &source);
            let error = result.unwrap_err();
            assert!(
                error.ends_with("the host has stopped the script"),
                "{mode}, {source}: {error}"
            );
            assert!(!is_changed, "{mode}, {source}");
        }
    }
}

#[test]
fn no_function_of_the_script_starts_once_the_time_is_up() {
    for source in functions_of_the_script() {
        for (mode, mut vm) in vm_in_each_mode() {
            vm.limit(Limits {
                time: Some(HOUR),
                ..Limits::default()
            });
            // SAFETY: a script with a limit of the time calls this.
            offer_marks(&mut vm, |state| unsafe { state.end_time() });
            let (is_changed, result) = changes_what_is_shared(&mut vm, &source);
            let error = result.unwrap_err();
            assert!(
                error.ends_with("the script takes longer than its limit of 3600s"),
                "{mode}, {source}: {error}"
            );
            assert!(!is_changed, "{mode}, {source}");
        }
    }
}

/// Gives scripts `mark`, which must never run, and `stop_then_mark`, which calls `end` first and is `mark` from then on.
pub(crate) fn offer_marks(vm: &mut Vm, end: impl Fn(&State<'_>) + Copy + 'static) {
    let mark = || NOTES.with_borrow_mut(|notes| notes.push("never".into()));
    vm.register(c"stop", move |state| {
        end(&state);
        state.return_nothing()
    })
    .unwrap();
    vm.register(c"mark", move |state| {
        mark();
        state.return_nothing()
    })
    .unwrap();
    MAY_END.set(false);
    vm.register(c"stop_then_mark", move |state| {
        if MAY_END.replace(true) {
            mark();
        } else {
            end(&state);
        }
        state.return_nothing()
    })
    .unwrap();
}

/// Such functions start without a turn of a loop, a call or a return in Luau.
#[test]
fn no_rust_function_starts_once_the_host_has_stopped_the_script() {
    let of_tasks = [
        "task.defer(stop) task.defer(mark) task.delay(0, mark)",
        "coroutine.finally(coroutine.running(), mark) stop() while true do end",
        "local inner = coroutine.create(function() stop() while true do end end)
        coroutine.finally(inner, mark) coroutine.resume(inner)",
        "local inner = coroutine.create(stop) coroutine.finally(inner, mark) task.defer(inner)",
        "local inner = coroutine.create(stop) coroutine.finally(inner, mark) coroutine.resume(inner)",
        "task.spawn(stop_and_go_on) task.spawn(stop_and_go_on)",
        "stop() pcall(mark)",
    ];
    for source in of_tasks.into_iter().chain(CALLED_BY_C_CODE) {
        // A limit for requests needs callbacks of Luau as well.
        for limits in [&[][..], &[Some(HOUR)], &[Some(HOUR), None]] {
            for (mode, vm) in vm_in_each_mode() {
                no_rust_function_starts_after_a_stop(mode, vm, source, limits);
            }
        }
    }
}

#[test]
fn no_rust_function_starts_once_the_time_is_up() {
    for source in CALLED_BY_C_CODE {
        for (mode, mut vm) in vm_in_each_mode() {
            vm.limit(Limits {
                time: Some(HOUR),
                ..Limits::default()
            });
            // SAFETY: a script with a limit of the time calls this.
            offer_marks(&mut vm, |state| unsafe { state.end_time() });
            let (notes, result) = run_in(&mut vm, source);
            let error = result.unwrap_err();
            assert!(
                error.ends_with("the script takes longer than its limit of 3600s"),
                "{mode}, {source}: {error}"
            );
            // The loop may still tell of a task that failed.
            assert!(!notes.contains("never"), "{mode}, {source}: {notes}");
        }
    }
}

fn notes_number<const NUMBER: u8>(state: State<'_>) -> Returned<'_> {
    NOTES.with_borrow_mut(|notes| notes.push(NUMBER.to_string()));
    state.return_nothing()
}

/// A host that only could stop the script changes nothing.
#[test]
fn what_c_code_calls_runs_if_nothing_stops_the_script() {
    let mut vm = vm();
    let _unused = vm.stop_handle();
    vm.register(c"first", notes_number::<1>).unwrap();
    vm.register(c"second", notes_number::<2>).unwrap();
    vm.register(c"third", notes_number::<3>).unwrap();
    for end in ["coroutine.resume(c)", "coroutine.close(c)", "task.defer(c)"] {
        let source = format!(
            "local c = coroutine.create(function() end)
            coroutine.finally(c, first) coroutine.finally(c, second) coroutine.finally(c, third) {end}"
        );
        let (notes, result) = run_in(&mut vm, &source);
        result.unwrap();
        assert_eq!(notes, "3 2 1", "{end}");
    }
    let (notes, result) = run_in(&mut vm, "xpcall(error, first)");
    result.unwrap();
    assert_eq!(notes, "1");
}

const HOUR: Duration = Duration::from_secs(3600);

/// A new VM with native code and one without, each with what to call that.
fn vm_in_each_mode() -> [(&'static str, Vm); 2] {
    [
        ("native code", vm()),
        (
            "interpreter",
            with_functions(Vm::without_native_code().unwrap()),
        ),
    ]
}

/// The limits for requests are set one after another.
fn no_rust_function_starts_after_a_stop(
    mode: &str,
    mut vm: Vm,
    source: &str,
    limits: &[Option<Duration>],
) {
    let handle = vm.stop_handle();
    HANDLE.set(Some(handle));
    for &request in limits {
        vm.limit(Limits {
            request,
            ..Limits::default()
        });
    }
    offer_marks(&mut vm, |_| HANDLE.take().unwrap().stop());
    // Both go on in the same round, and the first of them stops the script.
    vm.offer_async(c"stop_and_go_on", async || {
        sleep(Duration::from_millis(1)).await;
        match HANDLE.take() {
            Some(handle) => handle.stop(),
            None => NOTES.with_borrow_mut(|notes| notes.push("never".into())),
        }
    })
    .unwrap();
    let (notes, result) = run_in(&mut vm, source);
    let error = result.unwrap_err();
    assert!(
        error.ends_with("the host has stopped the script"),
        "{mode}, {source}: {error}"
    );
    // The loop may still tell of a task that failed.
    assert!(!notes.contains("never"), "{mode}, {source}: {notes}");
}

/// Before the script, after it, and once the VM is gone.
#[test]
fn a_host_can_stop_a_script_at_any_time() {
    let mut vm = vm();
    let handle = vm.stop_handle();
    assert_eq!(run_in(&mut vm, "note('on')"), ("on".into(), Ok(())));
    handle.clone().stop();
    let error = "the host has stopped the script";
    let (notes, result) = run_in(&mut vm, "note('never')");
    assert_eq!(notes, "");
    assert!(result.unwrap_err().ends_with(error));
    drop(vm);
    handle.stop();

    // Close to the end of a script, and to that of its VM.
    for time in 0..200 {
        let mut vm = with_functions(Vm::new().unwrap());
        let handle = vm.stop_handle();
        let stopper = thread::spawn(move || {
            thread::sleep(Duration::from_micros(time * 10));
            handle.stop();
        });
        let (_, result) = run_in(&mut vm, "for _ = 1, 100 do task.deferSelf() end");
        drop(vm);
        stopper.join().unwrap();
        assert!(result.is_ok() || result.unwrap_err().ends_with(error));
    }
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
            ..Limits::default()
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
        memory: Some(4 << 20),
        ..Limits::default()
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
fn an_error_of_what_the_script_leaves_for_its_end_is_told_too() {
    let source = "
        coroutine.finally(coroutine.running(), function()
            coroutine.finally(coroutine.running(), function() note('last') error('third', 0) end)
            error('second', 0)
        end)
        error('first', 0)";
    assert_eq!(
        failure(source),
        ("!first !second last".into(), "third".into())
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
        task.wait(0.05)";
    assert_eq!(notes(source), "cancelled dead");
    let source = "
        local cleanup
        coroutine.finally(coroutine.running(), function()
            cleanup = coroutine.running()
            task.wait(0.05)
        end)
        task.delay(0.01, function() assert(coroutine.close(cleanup)) note('closed') end)";
    assert_eq!(notes(source), "closed");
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
        let error = result.err().unwrap_or_default();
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
            error('failed', 0)
        end)
        coroutine.finally(coroutine.running(), function() note(`last {call_all()}`) end)
        task.defer(coroutine.running())
        coroutine.yield()
        error('over', 0)";
    assert_eq!(
        failure(source),
        ("true !failed finalizer 1 !over last 1".into(), "".into())
    );
}

#[test]
fn an_error_can_show_the_stack() {
    let mut vm = vm();
    vm.show_stack();
    let source = "
        local function fails(depth, ...) if depth > 0 then fails(depth - 1) end error('no', 0) end
        task.spawn(function() task.wait() fails(1) end)
        task.wait(0.01)
        fails(30)";
    let (notes, result) = run_in(&mut vm, source);
    let line = "main.luau:2 function fails\n";
    let short = format!("stacktrace:\n[C] function error\n{line}{line}main.luau:3\n");
    let long = format!(
        "no\nstacktrace:\n[C] function error\n{}... (+13 frames)\n{}main.luau:5\n",
        line.repeat(9),
        line.repeat(9)
    );
    assert_eq!(notes, format!("!no\n{short}"));
    assert_eq!(result, Err(long));
    // As in Luau, however long a name is.
    let name = "x".repeat(10_000);
    let source = format!("local function {name}(...) error('no', 0) end {name}()");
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

mod corners;
