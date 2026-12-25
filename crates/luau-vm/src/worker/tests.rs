//! Workers, where the feature does not show it from outside.

use std::{
    cell::RefCell,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use super::{LONGEST_END, WorkerThread};
use crate::{
    Error, Files, Module, Permissions, Vm, limits::Limits, task_functions, tests::ALLOCATIONS_LEFT,
    worker_functions,
};

thread_local! {
    static NOTES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static WORKERS: Arc<()> = Arc::default();
}

const MODULES: &[Module] = &[
    Module {
        name: c"@neoc/task",
        functions: task_functions,
        modules: Vec::new,
        refused: Vec::new,
        methods_of: None,
    },
    Module {
        name: c"@neoc/vm",
        functions: worker_functions,
        modules: Vec::new,
        refused: Vec::new,
        methods_of: None,
    },
];

/// Holds up the worker of the module `gate` until it is open.
static GATE: AtomicBool = AtomicBool::new(false);

const FILES: [(&str, &str); 12] = [
    (
        "gate",
        "local calls = 0
        return {
            wait = function() while not is_gate_open() do end end,
            count = function() calls += 1 return calls end,
        }",
    ),
    (
        "fails_at_end",
        "return function() coroutine.finally(coroutine.running(), function() error('at the end') end) end",
    ),
    (
        "echo",
        "local calls = 0
        return {
            echo = function(...) return ... end,
            count = function() calls += 1 return calls end,
            larger = function(number) return number + 1 end,
            fail = function(error_) error(error_) end,
            give_function = function() return print end,
            say = function(...) print(...) end,
            fill = function() local all = {} while true do pcall(table.insert, all, string.rep('x', 1000) .. #all) end end,
            cancel = function() task.delay(0, coroutine.close, coroutine.running()) coroutine.yield() end,
            finish = function(seconds) task.wait(seconds) return 'done' end,
            hostile = function() setfenv(3, {}) for name in getfenv(0) do error(name) end return 'answered' end,
            fail_at_end = require('./fails_at_end'),
            fail_badly = function() error(setmetatable({}, { __tostring = function() error() end })) end,
            fail_with_function = function() error(setmetatable({ print }, { __tostring = function() return 'as text' end })) end,
            fail_with_bytes = function() error(setmetatable({ print }, { __tostring = function() return '\\255' end })) end,
            fail_and_change = function()
                error(setmetatable({ code = 'changes' }, { __tostring = function(self) self.f = print return 'changed' end }))
            end,
            nest = function(depth) return if depth == 0 then 0 else 1 + select(2, vm.create('./echo').nest(depth - 1)) end,
            count_all = function(...) return select('#', ...) end,
            give = function(count) return table.unpack(table.create(count, 1)) end,
            forget = function() coroutine.yield() end,
            collect = function() for _ = 1, 200 do table.create(10000, 1) end end,
            load = function(path) vm.create(path) end,
            forge = function()
                task.spawn(debug.info(3, 'f'), 1, function() return 'forged' end)
                return 'mine'
            end,
            pry = function()
                local caller, found = coroutine.running(), {}
                error(setmetatable({}, { __tostring = function()
                    for level = 0, 100 do
                        local name, runs, known = debug.info(caller, level, 'nsf')
                        if not name then break end
                        if runs == '[C]' then
                            table.insert(found, name)
                            for _, arguments in { {}, { 1, 2 }, { {}, {} }, { 'text', print } } do
                                task.spawn(pcall, known, table.unpack(arguments))
                            end
                        end
                    end
                    return table.concat(found, ' ')
                end }))
            end,
            break_later = function() task.delay(0, error, 'broken') end,
            not_a_function = 1,
        }",
    ),
    ("busy", "return { spin = function() while true do pcall(function() error() end) end end }"),
    ("loads_forever", "while true do end"),
    ("starts_itself", "return vm.create('./starts_itself')"),
    ("starts_busy", "local busy = vm.create('./busy') return { spin = function() busy.spin() end }"),
    ("nothing", "return 1"),
    ("nothing_but_busy", "task.defer(function() while true do end end) return 1"),
    ("list", "return { print }"),
    ("fails", "error({ code = 'closed' })"),
    ("fails_badly", "error(setmetatable({}, { __tostring = function() error() end }))"),
];

/// Counts how many VMs there are with these files.
struct Shop {
    _counted: Arc<()>,
}

impl Files for Shop {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(Path::new("/shop").join(name))
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.file_name().unwrap().into()
    }

    fn real_path(&self, file: &Path) -> Option<PathBuf> {
        self.read(file).ok().map(|_| file.to_owned())
    }

    fn is_directory(&self, path: &Path) -> bool {
        path == Path::new("/shop")
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        FILES
            .iter()
            .find(|(name, _)| file == Path::new("/shop").join(name).with_extension("luau"))
            .map(|(_, source)| [PRELUDE, source].concat().into())
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
}

const PRELUDE: &str = "local task, vm = require('@neoc/task'), require('@neoc/vm') ";

fn add_shop(vm: &mut Vm, counted: Arc<()>) -> Result<(), Error> {
    vm.add_require(
        Shop { _counted: counted },
        MODULES,
        Permissions::everything(),
    )
}

fn worker_vm() -> Result<Vm, Error> {
    worker_vm_with(Arc::default())
}

fn worker_vm_with(counted: Arc<()>) -> Result<Vm, Error> {
    // Without native code, which takes long to make under valgrind.
    let mut vm = Vm::without_native_code()?;
    add_shop(&mut vm, counted)?;
    vm.offer(c"is_gate_open", || GATE.load(Ordering::Relaxed))?;
    vm.add_workers(worker_vm);
    Ok(vm)
}

fn with_notes(mut vm: Vm) -> Vm {
    vm.offer(c"note", |text: &str| {
        NOTES.with_borrow_mut(|notes| notes.push(text.to_owned()));
    })
    .unwrap();
    vm
}

fn run_in(vm: &mut Vm, source: &str) -> (String, Result<(), Error>) {
    NOTES.take();
    let source = format!("{PRELUDE}{source}");
    let result = vm.run(c"@main.luau", source.as_bytes());
    (NOTES.take().join(" "), result)
}

fn run(source: &str) -> (String, Result<(), Error>) {
    run_in(&mut with_notes(worker_vm().unwrap()), source)
}

fn notes(source: &str) -> String {
    let (notes, result) = run(source);
    result.unwrap();
    notes
}

#[test]
fn values_arrive_as_they_were() {
    let source = "
        local worker = vm.create('./echo')
        local function echo(...) return select(select('#', ...) + 1, worker.echo(...)) end
        local list = { 1, 2, 3, nil, 5, name = 'pears', [0.5] = true, [false] = 'no' }
        list.itself, list.twice, list.again = list, { 'x' }, nil
        list.again = list.twice
        list[list.twice] = 'a key'
        local copy, none, text, last = echo(list, nil, 'zero\\0\\xff', nil)
        assert(copy ~= list and copy.itself == copy and copy.twice == copy.again and copy[copy.twice] == 'a key')
        assert(copy[1] == 1 and copy[3] == 3 and copy[4] == nil and copy[5] == 5)
        assert(copy.name == 'pears' and copy[0.5] == true and copy[false] == 'no')
        assert(none == nil and text == 'zero\\0\\xff' and select('#', echo(nil, nil)) == 2 and select('#', echo()) == 0)
        assert(getmetatable(echo(setmetatable({}, {}))) == nil)
        -- 40 levels of this would be 2^40 tables, if each were copied as often as it is there.
        local wide = {}
        for _ = 1, 40 do wide = { wide, wide } end
        wide = echo(wide)
        assert(wide[1] == wide[2])
        -- One in the other, 100,000 times.
        local deep = {}
        for _ = 1, 100000 do deep = { deep } end
        assert(echo(deep)[1][1])
        -- A gigabyte, if the text were copied each time.
        local same = echo(table.create(10000, string.rep('x', 100000)))
        assert(#same == 10000 and same[10000] == string.rep('x', 100000))
        note('same')";
    assert_eq!(notes(source), "same");
}

#[test]
fn integers_keep_every_digit() {
    let mut vm = with_notes(worker_vm().unwrap());
    vm.offer(c"largest", || u64::MAX - 1).unwrap();
    vm.offer(c"smallest", || i64::MIN).unwrap();
    let source = "
        local worker = vm.create('./echo')
        note(tostring(select(2, worker.larger(largest()))))
        note(tostring(select(2, worker.larger(smallest()))))
        assert(select(2, worker.echo(largest())) == largest())";
    assert_eq!(
        run_in(&mut vm, source),
        ("18446744073709551615 -9223372036854775807".into(), Ok(()))
    );
}

#[test]
fn a_worker_keeps_what_it_has() {
    let source = "
        local one, two = vm.create('./echo'), vm.create('./echo')
        note(one.count() .. one.count() .. two.count())
        assert(one.not_a_function == nil)";
    assert_eq!(notes(source), "121");
}

/// Runs a script that can use `why` to note the error of a call. Its notes must have these texts, in this order.
fn check_notes(source: &str, expected: &[&str]) {
    let notes = notes(&format!(
        "local worker = vm.create('./echo')
        local function create(path) return vm.create(path) end
        local function why(...)
            local _, problem = pcall(...)
            note(`{{if type(problem) == 'table' then problem.code or '-' else ''}}{{tostring(problem)}};`)
        end
        {source}"
    ));
    let mut rest = notes.as_str();
    for expected in expected {
        let found = rest.find(expected);
        assert!(found.is_some(), "{expected} is not in {rest}, of {notes}");
        rest = &rest[found.unwrap() + expected.len()..];
    }
}

#[test]
fn an_error_of_a_call_reaches_its_caller() {
    let source = "
        why(worker.fail, 'text')
        why(worker.fail, { code = 'gone' })
        why(worker.fail, nil)
        why(worker.cancel)
        why(worker.give_function)
        why(worker.fail_badly)
        why(worker.fail_with_function)
        why(worker.fail_and_change)
        why(worker.echo, print)
        why(worker.echo, { { print } })
        note(`{select(2, pcall(worker.fail_with_bytes)) == '\\255'};`)
        note(worker.hostile())";
    check_notes(
        source,
        &[
            "text;",
            "gonetable: ",
            "nil;",
            "the call was cancelled;",
            "Failed to copy arguments between VMs;",
            "an error that cannot be shown;",
            "as text;",
            "changeschanged;",
            "Failed to copy arguments between VMs;",
            "Failed to copy arguments between VMs;",
            "true;",
            "answered",
        ],
    );
}

#[test]
fn a_call_has_room_for_so_many_values() {
    let source = "
        why(worker.count_all, table.unpack(table.create(7001, 1)))
        note(select(7000, worker.count_all(table.unpack(table.create(6999, 1)))) .. ';')
        why(worker.count_all, table.unpack(table.create(7000, 1)))
        why(worker.give, 7000)
        why(worker.give, 7001)
        why(worker.give, 7990)
        note(select('#', worker.give(6999)) .. ';')";
    check_notes(
        source,
        &[
            "a worker has room for 7000 arguments;",
            "6999;",
            "a call of a worker has room for 7000 arguments and results together;",
            "a call of a worker has room for 7000 arguments and results together;",
            "a worker has room for 7000 results;",
            "a worker has room for 7000 results;",
            "7000;",
        ],
    );
}

#[test]
fn a_worker_that_cannot_start_says_why() {
    let source = "
        why(create, './fails')
        why(create, './fails_badly')
        why(create, './nothing')
        assert(next(vm.create('./list')) == nil)
        why(create, './missing')
        why(create, './starts_itself')
        why(vm.create, './echo')
        why(vm.create)";
    check_notes(
        source,
        &[
            "main.luau:2: Failed to spawn, target module error: unknown error while running module\nstacktrace:\n;",
            "Failed to spawn, target module error: unknown error while running module\nstacktrace:\n;",
            "Module ./nothing did not return a table;",
            "could not resolve child component \"missing\"\nstacktrace:\n;",
            "too many workers that start another one while they load\nstacktrace:\n",
            "Failed to spawn, target module error: require is not supported in this context\nstacktrace:\n;",
            "missing argument #1 to 'create' (string expected);",
        ],
    );
}

#[test]
fn a_call_gets_its_own_answer() {
    let source = "
        note(worker.forge() .. ';')
        note(select(2, worker.nest(25)) .. ';')
        note(select(2, worker.finish(0.01)))";
    check_notes(source, &["mine;", "25;", "done"]);
}

#[test]
fn a_call_that_is_cancelled_before_its_turn_never_runs() {
    let mut vm = with_notes(worker_vm().unwrap());
    vm.offer(c"open_gate", || GATE.store(true, Ordering::Relaxed))
        .unwrap();
    // Also if the script goes on without waiting until the worker has had time for the call.
    for goes_on in [
        "",
        "local start = os.clock() while os.clock() - start < 0.1 do end",
    ] {
        GATE.store(false, Ordering::Relaxed);
        let source = format!(
            "local worker = vm.create('./gate')
            local blocks = task.spawn(worker.wait)
            local queued = task.spawn(worker.count)
            task.wait()
            coroutine.close(queued)
            open_gate() {goes_on}
            note(`{{worker.count()}}`)"
        );
        assert_eq!(run_in(&mut vm, &source), ("1".into(), Ok(())));
    }
}

/// All end soon, whatever they are doing.
#[test]
fn workers_end_with_the_script() {
    let start = Instant::now();
    for (source, end) in [
        (
            "local spins = task.spawn(vm.create('./busy').spin) task.wait(0.05) coroutine.close(spins)",
            None,
        ),
        (
            "task.spawn(vm.create('./starts_busy').spin) task.wait(0.05) error('no')",
            Some("main.luau:1: no"),
        ),
        (
            "task.spawn(vm.create('./echo').load, './loads_forever') task.wait(0.05) error('no')",
            Some("main.luau:1: no"),
        ),
        (
            "task.spawn(vm.create('./echo').finish, 60) task.wait(0.05) error('no')",
            Some("main.luau:1: no"),
        ),
        ("vm.create('./echo')", None),
    ] {
        assert_eq!(run(source).1.err().as_deref(), end, "{source}");
    }
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn an_error_ends_its_task_and_the_worker_goes_on() {
    static REPORTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn reporting_vm() -> Result<Vm, Error> {
        let mut vm = worker_vm()?;
        vm.report_failed_tasks(|error| REPORTED.lock().unwrap().push(error.into()));
        vm.add_workers(reporting_vm);
        Ok(vm)
    }
    let mut vm = with_notes(reporting_vm().unwrap());
    let source = "
        local worker = vm.create('./echo')
        worker.break_later()
        worker.finish(0.05)
        note(worker.count() .. '')
        worker.fail_at_end()
        worker.finish(0.05)";
    assert_eq!(
        run_in(&mut vm, source),
        ("1".into(), Err("a task of the script failed".into()))
    );
    // A worker that is stopped has not failed.
    let source = "
        local worker = vm.create('./echo')
        for _ = 1, 3 do task.spawn(worker.finish, 60) end
        task.spawn(vm.create('./busy').spin)
        task.wait(0.05)
        error('ends', 0)";
    assert_eq!(run_in(&mut vm, source).1, Err("ends".into()));
    assert_eq!(
        *REPORTED.lock().unwrap(),
        ["broken", "fails_at_end.luau:1: at the end"]
    );
}

#[test]
fn a_worker_that_nobody_can_call_ends() {
    let mut vm = with_notes(worker_vm().unwrap());
    let counted = WORKERS.with(Arc::clone);
    vm.add_workers(move || worker_vm_with(counted.clone()));
    // The one here and the one in the function above are not of workers.
    vm.offer(c"workers", || {
        WORKERS.with(|counted| Arc::strong_count(counted) as u32 - 2)
    })
    .unwrap();
    let source = "
        -- One that is refused is stopped, whatever it has started.
        assert(not pcall(function() vm.create('./nothing_but_busy') end))
        assert(workers() == 0)
        for _ = 1, 20 do vm.create('./echo').count() end
        assert(workers() > 0)
        local start = os.clock()
        while workers() > 0 and os.clock() - start < 10 do
            -- Luau collects garbage as it makes more of it.
            for _ = 1, 200 do table.create(10000, 1) end
            task.wait(0.01)
        end
        note(tostring(workers()))";
    assert_eq!(run_in(&mut vm, source), ("0".into(), Ok(())));
}

/// Such as one that hides what scripts print.
#[test]
fn a_worker_keeps_the_print_of_its_host() {
    static PRINTED: AtomicU32 = AtomicU32::new(0);

    fn silent_vm() -> Result<Vm, Error> {
        let mut vm = worker_vm()?;
        vm.offer(c"print", |_: &str| {
            PRINTED.fetch_add(1, Ordering::Relaxed);
        })?;
        vm.add_workers(silent_vm);
        Ok(vm)
    }
    let source = b"require('@neoc/vm').create('./echo').say('pears')";
    silent_vm().unwrap().run(c"@main.luau", source).unwrap();
    assert_eq!(PRINTED.load(Ordering::Relaxed), 1);
}

#[test]
fn a_call_that_the_worker_forgets_fails() {
    let source = "
        local worker = vm.create('./echo')
        task.spawn(function() note(select(2, pcall(worker.forget))) forgotten = true end)
        while not forgotten do worker.collect() end";
    assert_eq!(
        notes(source),
        "nothing in the worker goes on with this call"
    );
}

#[test]
fn an_idle_worker_finds_the_call_that_it_forgot() {
    let source = "
        local worker = vm.create('./echo')
        note(select(2, pcall(worker.forget)))
        note((worker.echo('goes on')))";
    assert_eq!(
        notes(source),
        "nothing in the worker goes on with this call goes on"
    );
}

#[test]
fn a_vm_without_workers_says_so() {
    let mut vm = Vm::without_native_code().unwrap();
    add_shop(&mut vm, Arc::default()).unwrap();
    let error = vm.run(c"@main.luau", b"require('@neoc/vm').create('./echo')");
    assert_eq!(
        error.unwrap_err(),
        "main.luau:1: this program has no workers"
    );
}

#[test]
fn a_script_and_its_workers_have_limits_of_their_own() {
    // Apart, because valgrind takes long to fill the memory.
    fn vm_with_time_limit() -> Result<Vm, Error> {
        let mut vm = worker_vm()?;
        vm.add_workers(vm_with_time_limit);
        vm.limit(Limits {
            time: Some(Duration::from_millis(1500)),
            memory: None,
        });
        Ok(vm)
    }
    fn vm_with_memory_limit() -> Result<Vm, Error> {
        let mut vm = worker_vm()?;
        vm.add_workers(vm_with_memory_limit);
        vm.limit(Limits {
            time: None,
            memory: Some(4 << 20),
        });
        Ok(vm)
    }
    type NewVm = fn() -> Result<Vm, Error>;
    let start = Instant::now();
    for (new_vm, source, expected) in [
        (
            vm_with_time_limit as NewVm,
            "vm.create('./busy').spin()",
            "the script takes longer than its limit of 1.5s",
        ),
        (
            vm_with_time_limit,
            "vm.create('./loads_forever')",
            "the script takes longer than its limit of 1.5s",
        ),
        (
            vm_with_memory_limit,
            "vm.create('./echo').fill()",
            "echo.luau:9: the script needs more memory than its limit of 4 MiB",
        ),
    ] {
        let mut vm = with_notes(new_vm().unwrap());
        let error = run_in(&mut vm, source).1.unwrap_err();
        assert!(error.ends_with(expected), "{source}: {error}");
        vm.limit(Limits::default());
        vm.add_workers(worker_vm);
        assert_eq!(
            run_in(&mut vm, "note(tostring(vm.create('./echo').count()))"),
            ("1".into(), Ok(()))
        );
    }
    assert!(start.elapsed() < Duration::from_secs(20));
}

/// Valgrind sees what leaks, and what is used after it was freed.
#[test]
fn running_out_of_memory_leaves_the_vm_in_order() {
    let mut vm = with_notes(Vm::without_native_code().unwrap());
    add_shop(&mut vm, Arc::default()).unwrap();
    vm.add_workers(worker_vm);
    vm.offer(c"refuse_after", |allocations: u32| {
        ALLOCATIONS_LEFT.set(Some(allocations));
    })
    .unwrap();
    let mut refused = 0;
    for allocations in 0..40 {
        // Half of the times while it starts the worker, and half while it calls one.
        let refuse = format!("refuse_after({})", allocations / 2);
        let (first, second) = if allocations % 2 == 0 {
            (refuse, String::new())
        } else {
            (String::new(), refuse)
        };
        let source = format!(
            "{first}
            local worker = vm.create('./echo')
            {second}
            -- Large ones, because Luau has room for several small ones in one allocation.
            for i = 1, 10 do worker.echo({{ table.create(300, i), string.rep('x', 2000) .. i }}, i) end",
        );
        let result = run_in(&mut vm, &source).1;
        ALLOCATIONS_LEFT.set(None);
        refused += u32::from(result == Err("not enough memory".into()));
        run_in(&mut vm, "assert(vm.create('./echo').echo(1) == 1)")
            .1
            .unwrap();
    }
    assert!(refused > 20, "{refused}");
}

/// Its thread is there until a function of Rust returns, which can take for ever.
#[test]
fn a_worker_that_blocks_does_not_hold_up_the_end() {
    let start = || {
        let (running, ended) = mpsc::channel();
        let (release, blocked) = mpsc::channel::<()>();
        let thread = thread::spawn(move || {
            let _running = running;
            let _ = blocked.recv();
        });
        (WorkerThread { thread, ended }, release)
    };
    let (blocked, _release) = start();
    assert!(!blocked.join(Instant::now()));
    let (released, release) = start();
    drop(release);
    assert!(released.join(Instant::now() + LONGEST_END));
}

/// `debug.info` gives a script the functions that run in a coroutine that it knows.
#[test]
fn a_module_can_do_no_harm_with_functions_of_its_worker() {
    let source = "note(tostring(select(2, pcall(vm.create('./echo').pry))))";
    assert_eq!(notes(source), "fail");
}
