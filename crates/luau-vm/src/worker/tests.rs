//! Workers, where the feature does not show it from outside.

use std::{
    cell::RefCell,
    ffi::CString,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use super::{HELD_UP, scope::Scope};
use crate::{
    Coded, Error, Everything, Files, Module, Vm, WorkerLimits, limits::Limits, task_functions,
    tests::ALLOCATIONS_LEFT, worker_functions,
};

/// Few enough for a test to start all of them.
const FEW_WORKERS: WorkerLimits = WorkerLimits {
    workers: 3,
    copied_bytes: 1 << 20,
};

thread_local! {
    static NOTES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Each VM of the test that counts them holds a clone.
    static LIVE_VM_TOKEN: Arc<()> = Arc::default();
    /// Holds up the worker of the module `gate` until it is open. The test shares it with the threads of its workers: see `gated_vm`.
    static GATE: RefCell<Arc<AtomicBool>> = RefCell::default();
    /// Of the script, for functions of Rust that wait for its workers.
    static SCOPE: RefCell<Option<Arc<Scope>>> = const { RefCell::new(None) };
}

const MODULES: &[Module] = &[
    Module::of_functions(c"@neoc/task", task_functions),
    Module::of_functions(c"@neoc/vm", worker_functions),
];

const FILES: [(&str, &str); 25] = [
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
            give_text = function(size) return string.rep('x', size) end,
            fail_with_text = function(size) error(string.rep('x', size)) end,
            fail_with_code = function(size)
                error(setmetatable({ code = string.rep('x', size) }, { __tostring = function(self) return self.code .. '.' end }))
            end,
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
            cancel_badly = function()
                coroutine.finally(coroutine.running(), function() error('late') end)
                task.delay(0, coroutine.close, coroutine.running())
                coroutine.yield()
            end,
            fill_after = function(seconds)
                task.wait(seconds)
                local all = {}
                while true do table.insert(all, string.rep('x', 1000) .. #all) end
            end,
            ask = function(name) require(name) end,
            break_later = function() task.delay(0, error, 'broken') end,
            fail_for_ever = function() error(setmetatable({}, { __tostring = function() while true do end end })) end,
            fail_too_large = function() error(setmetatable({}, { __tostring = function() return string.rep('x', 5000000) end })) end,
            not_a_function = 1,
        }",
    ),
    ("busy", "return { spin = function() while true do pcall(function() error() end) end end }"),
    ("loads_forever", "while true do end"),
    (
        "fills_as_it_loads",
        "local all = {} while true do table.insert(all, string.rep('x', 100000) .. #all) end",
    ),
    ("starts_itself", "return vm.create('./starts_itself')"),
    ("starts_busy", "local busy = vm.create('./busy') return { spin = function() busy.spin() end }"),
    (
        "starts_filling",
        "local worker = vm.create('./echo')
        return { spin = function() task.spawn(worker.fill) while true do end end }",
    ),
    (
        "fills_when_open",
        "return { fill = function()
            while not is_gate_open() do end
            local all = {} while true do table.insert(all, string.rep('x', 1000) .. #all) end
        end }",
    ),
    (
        "fills_and_never_starts",
        "task.spawn(vm.create('./echo').fill) while true do end",
    ),
    (
        "refused_and_filling",
        "task.defer(function() local all = {} while true do table.insert(all, string.rep('x', 100000) .. #all) end end)
        return 1",
    ),
    ("refused_and_failing", "task.defer(error, 'late') return 1"),
    ("fails_and_is_refused", "task.spawn(error, 'early') return 1"),
    ("fails_and_starts", "task.spawn(error, 'early') return {}"),
    (
        "starts_blocked_and_is_refused",
        "task.spawn(vm.create('./gate').wait) while count_arrivals() < 2 do end return 1",
    ),
    (
        "starts_one_blocked_and_is_refused",
        "task.spawn(vm.create('./gate').wait) while count_arrivals() < 1 do end return 1",
    ),
    ("starts_at_gate", "is_gate_open() return {}"),
    ("nothing", "return 1"),
    ("nothing_but_busy", "task.defer(function() while true do end end) return 1"),
    ("long_name", "return { [string.rep('x', 2000000)] = print }"),
    ("fails_with_long_text", "error(string.rep('x', 2000000), 0)"),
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
    vm.add_require(Shop { _counted: counted }, MODULES, Everything)
}

fn worker_vm() -> Result<Vm, Error> {
    worker_vm_with(Arc::default())
}

fn worker_vm_with(counted: Arc<()>) -> Result<Vm, Error> {
    // Without native code, which takes long to make under valgrind.
    let mut vm = Vm::without_native_code()?;
    add_shop(&mut vm, counted)?;
    vm.offer(c"is_gate_open", || {
        GATE.with_borrow(|gate| gate.load(Ordering::Relaxed))
    })?;
    vm.add_workers(WorkerLimits::default(), worker_vm);
    Ok(vm)
}

fn vm_with_memory_limit() -> Result<Vm, Error> {
    let mut vm = worker_vm()?;
    vm.add_workers(WorkerLimits::default(), vm_with_memory_limit);
    vm.limit(Limits {
        time: None,
        memory: Some(4 << 20),
    });
    Ok(vm)
}

/// A script in it can open the gate for its workers, whose VMs are from `new_vm`.
fn gated_vm(limits: WorkerLimits, new_vm: fn() -> Result<Vm, Error>) -> Vm {
    let mut vm = with_notes(worker_vm().unwrap());
    let gate = Arc::<AtomicBool>::default();
    GATE.set(gate.clone());
    vm.offer(c"open_gate", || set_gate(true)).unwrap();
    vm.add_workers(limits, move || {
        GATE.set(gate.clone());
        new_vm()
    });
    vm
}

fn set_gate(is_open: bool) {
    GATE.with_borrow(|gate| gate.store(is_open, Ordering::Relaxed));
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
            local is_ok, problem = pcall(...)
            assert(not is_ok)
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
        why(worker.cancel_badly)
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
            "the call was cancelled;",
            "Failed to copy arguments between VMs: a function;",
            "an error that cannot be shown;",
            "as text;",
            "changeschanged;",
            "Failed to copy arguments between VMs: a function;",
            "Failed to copy arguments between VMs: a function;",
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
        why(vm.create, './echo')
        why(vm.create)";
    check_notes(
        source,
        &[
            "main.luau:2: Failed to spawn, target module error: unknown error while running module\nstacktrace:\n;",
            "Failed to spawn, target module error: unknown error while running module\nstacktrace:\n;",
            "Module ./nothing did not return a table;",
            "could not resolve child component \"missing\"\nstacktrace:\n;",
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
    let mut vm = gated_vm(WorkerLimits::default(), worker_vm);
    // Also if the script goes on without waiting until the worker has had time for the call.
    for goes_on in [
        "",
        "local start = os.clock() while os.clock() - start < 0.1 do end",
    ] {
        set_gate(false);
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
        vm.add_workers(WorkerLimits::default(), reporting_vm);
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
    let counted = LIVE_VM_TOKEN.with(Arc::clone);
    vm.add_workers(WorkerLimits::default(), move || {
        worker_vm_with(counted.clone())
    });
    // The one here and the one in the function above are not of workers.
    vm.offer(c"workers", || {
        LIVE_VM_TOKEN.with(|counted| Arc::strong_count(counted) as u32 - 2)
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
        vm.add_workers(WorkerLimits::default(), silent_vm);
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
        vm.add_workers(WorkerLimits::default(), vm_with_time_limit);
        vm.limit(Limits {
            time: Some(Duration::from_millis(1500)),
            memory: None,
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
        vm.add_workers(WorkerLimits::default(), worker_vm);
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
    vm.add_workers(WorkerLimits::default(), worker_vm);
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

const ONE_WORKER: WorkerLimits = WorkerLimits {
    workers: 1,
    copied_bytes: 1 << 20,
};

/// What a function of Rust waits for, which can take for ever.
struct Gate {
    /// Only ever goes up.
    arrivals: AtomicUsize,
    is_open: AtomicBool,
}

/// One for each test that needs one, because a function for scripts cannot hold anything.
static BLOCKING_GATES: [Gate; 9] = [const {
    Gate {
        arrivals: AtomicUsize::new(0),
        is_open: AtomicBool::new(false),
    }
}; 9];

fn blocking_vm<const INDEX: usize>() -> Result<Vm, Error> {
    let mut vm = worker_vm()?;
    vm.offer(c"is_gate_open", || {
        BLOCKING_GATES[INDEX]
            .arrivals
            .fetch_add(1, Ordering::Relaxed);
        while !BLOCKING_GATES[INDEX].is_open.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(1));
        }
        true
    })?;
    vm.offer(c"count_arrivals", count_arrivals::<INDEX>)?;
    vm.add_workers(WorkerLimits::default(), blocking_vm::<INDEX>);
    Ok(vm)
}

/// How many workers have come to this gate, also those that are through.
fn count_arrivals<const INDEX: usize>() -> usize {
    BLOCKING_GATES[INDEX].arrivals.load(Ordering::Relaxed)
}

/// Its script has ended without its only worker, which is there until the gate opens.
fn vm_with_blocked_worker<const INDEX: usize>() -> Vm {
    let mut vm = with_notes(worker_vm().unwrap());
    vm.add_workers(ONE_WORKER, blocking_vm::<INDEX>);
    vm.offer(c"count_arrivals", count_arrivals::<INDEX>)
        .unwrap();
    let source = "
        local blocks = task.spawn(vm.create('./gate').wait)
        for _ = 1, 10000 do
            if count_arrivals() == 1 then break end
            task.wait(0.001)
        end
        coroutine.close(blocks)";
    assert_eq!(run_in(&mut vm, source).1, Ok(()));
    assert_eq!(vm.count_workers(), 1);
    vm
}

#[test]
fn a_worker_that_blocks_is_left_behind_but_counts() {
    const INDEX: usize = 0;

    let mut vm = vm_with_blocked_worker::<INDEX>();
    assert!(!vm.wait_for_workers(Duration::ZERO));
    // It counts for new limits too.
    vm.add_workers(ONE_WORKER, blocking_vm::<INDEX>);
    // The next script does not get its place, and does not wait for it at its end.
    let start = Instant::now();
    let source = "note(select(2, pcall(function() vm.create('./echo') end)))";
    assert_eq!(
        run_in(&mut vm, source),
        (
            "main.luau:1: a script and its workers can have 1 workers at once".into(),
            Ok(())
        )
    );
    assert!(start.elapsed() < Duration::from_secs(4));
    BLOCKING_GATES[INDEX].is_open.store(true, Ordering::Relaxed);
    assert!(vm.wait_for_workers(Duration::MAX));
    assert_eq!(vm.count_workers(), 0);
    let source = "note(tostring(vm.create('./echo').count()))";
    assert_eq!(run_in(&mut vm, source), ("1".into(), Ok(())));
}

/// Also while one from before is still there: when that ends, it makes no room.
#[test]
fn a_script_that_can_have_no_workers_hears_of_it_at_once() {
    const INDEX: usize = 1;

    let mut vm = vm_with_blocked_worker::<INDEX>();
    let no_workers = WorkerLimits {
        workers: 0,
        ..ONE_WORKER
    };
    vm.add_workers(no_workers, blocking_vm::<INDEX>);
    let start = Instant::now();
    let source = "for _ = 1, 100 do assert(not pcall(function() vm.create('./echo') end)) end";
    assert_eq!(run_in(&mut vm, source).1, Ok(()));
    assert!(start.elapsed() < Duration::from_secs(5));
    BLOCKING_GATES[INDEX].is_open.store(true, Ordering::Relaxed);
}

#[test]
fn a_script_shares_its_limits_with_all_of_its_workers() {
    let mut vm = with_notes(worker_vm().unwrap());
    vm.add_workers(FEW_WORKERS, worker_vm);
    // The workers of the worker count too, although its own VM has other limits.
    let source = "
        local function why(...) note(`{select(2, pcall(...))};`) end
        why(function() vm.create('./starts_itself') end)
        why(vm.create('./echo').nest, 5)
        -- Those that nothing can call any more make room.
        for _ = 1, 10 do vm.create('./echo').count() end";
    let (notes, result) = run_in(&mut vm, source);
    assert_eq!(result, Ok(()));
    let too_many = "a script and its workers can have 3 workers at once";
    assert_eq!(notes.matches(too_many).count(), 2, "{notes}");
}

/// The one between never waits after its call, so it cannot pass the error on.
#[test]
fn a_script_has_failed_if_a_worker_of_a_worker_has() {
    let mut vm = with_notes(vm_with_memory_limit().unwrap());
    let source = "
        task.spawn(vm.create('./starts_filling').spin)
        task.wait(30)
        note('not ended')";
    let (notes, result) = run_in(&mut vm, source);
    assert_eq!(notes, "");
    let error = result.unwrap_err();
    assert!(error.contains("needs more memory"), "{error}");
}

/// In the first two, the script is held up by the one between, which never gets ready.
#[test]
fn a_worker_failure_ends_a_script_that_never_yields() {
    let mut vm = with_notes(vm_with_memory_limit().unwrap());
    vm.limit(Limits {
        time: Some(Duration::from_secs(60)),
        ..Limits::default()
    });
    for source in [
        "vm.create('./fills_and_never_starts')",
        "while true do pcall(function() vm.create('./fills_and_never_starts') end) end",
        // It never waits.
        "local worker = vm.create('./echo') task.spawn(worker.fill) while true do pcall(error) end",
    ] {
        let error = run_in(&mut vm, source).1.unwrap_err();
        assert!(error.contains("needs more memory"), "{error}");
    }
}

/// Runs a script that calls `let_worker_fail` once its worker is to fill its memory. That returns when the worker has ended, and `fail_late` does the
/// same before it raises an error. Until these return, nothing interrupts the script for that.
fn run_with_failing_worker(source: &str) -> Error {
    fn let_worker_fail() {
        set_gate(true);
        // The thread of the worker ends only after it has told of its error.
        let scope = SCOPE.with_borrow(Clone::clone).unwrap();
        assert!(scope.wait_for_all(Duration::from_secs(60)));
    }
    let mut vm = gated_vm(WorkerLimits::default(), vm_with_memory_limit);
    vm.limit(Limits {
        time: Some(Duration::from_secs(60)),
        ..Limits::default()
    });
    SCOPE.set(Some(vm.tasks().workers.as_ref().unwrap().scope.clone()));
    vm.offer(c"let_worker_fail", let_worker_fail).unwrap();
    vm.offer(c"fail_late", || {
        let_worker_fail();
        Err::<(), _>(Coded::new(&io::Error::other("own"), "own"))
    })
    .unwrap();
    let source = format!("task.spawn(vm.create('./fills_when_open').fill) {source}");
    run_in(&mut vm, &source).1.unwrap_err()
}

/// The worker fails while a function of Rust is about to return the error of the script, or in what the script has left for its end.
#[test]
fn a_script_keeps_its_own_error_if_a_worker_fails_after_it() {
    for source in [
        "fail_late()",
        "coroutine.finally(coroutine.running(), let_worker_fail) error('own')",
        "coroutine.finally(coroutine.running(), function() let_worker_fail() while true do end end) error('own')",
    ] {
        let error = run_with_failing_worker(source);
        assert!(error.ends_with("own"), "{error}");
    }
}

/// In the last one, the error of the script never gets to its text.
#[test]
fn a_worker_failure_interrupts_the_script_or_what_shows_its_error() {
    for source in [
        "local _, result = pcall(function() let_worker_fail() while true do end end)
        local _ = result.field.field",
        "error(setmetatable({}, { __tostring = function() let_worker_fail() while true do end end }))",
    ] {
        let error = run_with_failing_worker(source);
        assert!(error.contains("needs more memory"), "{error}");
    }
}

/// Its module has started a task that would fail after that, or use up its memory, or has failed before.
#[test]
fn a_worker_that_was_refused_does_nothing_more() {
    let mut vm = with_notes(vm_with_memory_limit().unwrap());
    let source = "
        for _ = 1, 5 do
            assert(not pcall(function() vm.create('./refused_and_failing') end))
            assert(not pcall(function() vm.create('./refused_and_filling') end))
            assert(not pcall(function() vm.create('./fails_and_is_refused') end))
            task.wait(0.01)
        end
        note('goes on')";
    assert_eq!(run_in(&mut vm, source), ("goes on".into(), Ok(())));
}

/// Its own limit ends it while it is loading, so its end has another reason than that it was refused.
#[test]
fn a_worker_that_reaches_a_limit_before_it_is_ready_is_only_an_error_of_create() {
    fn vm_with_time_limit() -> Result<Vm, Error> {
        let mut vm = worker_vm()?;
        vm.limit(Limits {
            time: Some(Duration::from_millis(100)),
            memory: None,
        });
        Ok(vm)
    }
    let mut vm = with_notes(worker_vm().unwrap());
    let mut check = |new_vm: fn() -> Result<Vm, Error>, path, expected| {
        vm.add_workers(WorkerLimits::default(), new_vm);
        let source = format!("note(select(2, pcall(function() vm.create('{path}') end)))");
        let (notes, result) = run_in(&mut vm, &source);
        assert_eq!(result, Ok(()), "{notes}");
        assert!(notes.contains(expected), "{notes}");
    };
    check(
        vm_with_time_limit,
        "./loads_forever",
        "takes longer than its limit",
    );
    check(
        vm_with_memory_limit,
        "./fills_as_it_loads",
        "needs more memory",
    );
}

#[test]
fn a_script_has_failed_if_a_task_did_before_its_worker_was_ready() {
    let result = run("vm.create('./fails_and_starts')").1;
    assert_eq!(result, Err("a task of the script failed".into()));
}

/// One is blocked in a call, and the other before it is ready.
#[test]
fn the_end_waits_once_if_a_worker_has_not_started() {
    end_with_blocked_workers::<2>("vm.create('./starts_at_gate')");
}

/// The script waits for the workers of one that was refused when the time runs out.
#[test]
fn the_end_waits_once_if_a_worker_was_refused() {
    end_with_blocked_workers::<3>("vm.create('./starts_blocked_and_is_refused')");
}

/// Two workers are there at the end, and the script waits 5 seconds for both together.
fn end_with_blocked_workers<const INDEX: usize>(start_second: &str) {
    let mut vm = with_notes(worker_vm().unwrap());
    vm.add_workers(WorkerLimits::default(), blocking_vm::<INDEX>);
    vm.limit(Limits {
        time: Some(Duration::from_secs(1)),
        ..Limits::default()
    });
    let start = Instant::now();
    let source = format!("task.spawn(vm.create('./gate').wait) task.wait() {start_second}");
    assert!(run_in(&mut vm, &source).1.is_err());
    assert!(
        start.elapsed() < Duration::from_secs(9),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(vm.count_workers(), 2);
    BLOCKING_GATES[INDEX].is_open.store(true, Ordering::Relaxed);
}

#[test]
fn a_worker_whose_vm_has_no_workers_answers() {
    let mut vm = with_notes(worker_vm().unwrap());
    vm.add_workers(WorkerLimits::default(), || {
        let mut vm = Vm::without_native_code()?;
        add_shop(&mut vm, Arc::default())?;
        Ok(vm)
    });
    let source = "
        local worker = vm.create('./echo')
        note(`{select(2, worker.larger(1))};{select(2, pcall(worker.fail, 'no'))};`)
        note(select(2, pcall(worker.nest, 1)))";
    let expected = "2;echo.luau:6: no; echo.luau:20: this program has no workers";
    assert_eq!(run_in(&mut vm, source), (expected.into(), Ok(())));
}

/// Also if it ends as soon as it has caught the error of its call, when the worker is still closing its VM.
#[test]
fn a_script_has_failed_if_a_worker_has() {
    let mut vm = with_notes(worker_vm().unwrap());
    vm.add_workers(WorkerLimits::default(), vm_with_memory_limit);
    for _ in 0..5 {
        let result = run_in(&mut vm, "pcall(vm.create('./echo').fill)").1;
        let error = result.unwrap_err();
        assert!(error.contains("needs more memory"), "{error}");
    }
}

#[test]
fn a_long_error_of_the_host_is_in_the_budget() {
    let mut vm = with_notes(worker_vm().unwrap());
    for (size, expected) in [(10, "main.luau:1: xxxxxxxxxx"), (2 << 20, "1 MiB together")] {
        vm.add_workers(FEW_WORKERS, move || Err("x".repeat(size)));
        let error = run_in(&mut vm, "vm.create('./echo')").1.unwrap_err();
        assert!(error.len() < 200, "{}", error.len());
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn a_long_name_of_a_script_is_in_the_budget() {
    let mut vm = with_notes(worker_vm().unwrap());
    vm.add_workers(FEW_WORKERS, worker_vm);
    let name = CString::new(format!("@{}/main.luau", "x".repeat(2 << 20))).unwrap();
    let source = format!("{PRELUDE} vm.create('./echo')");
    let error = vm.run(&name, source.as_bytes()).unwrap_err();
    assert!(error.contains("1 MiB together"), "{error}");
}

#[test]
fn copies_have_a_budget_together() {
    let mut vm = gated_vm(FEW_WORKERS, worker_vm);
    let source = "
        local function why(...) note(`{select(2, pcall(...))};`) end
        local text = string.rep('x', 600000)
        local one, other = vm.create('./gate'), vm.create('./echo')
        -- One alone is too large, as an argument, in a table and as a result.
        why(other.echo, text .. text)
        why(other.echo, table.create(100000, 1))
        why(other.give_text, 2000000)
        why(other.fail_with_text, 2000000)
        -- So are the path of a module, the names of its functions, and what it says of its end.
        why(function() vm.create('./' .. text .. text) end)
        why(function() vm.create('./long_name') end)
        why(function() vm.create('./fails_with_long_text') end)
        -- An error that is a text goes once.
        assert(#select(2, pcall(other.fail_with_text, 600000)) > 600000)
        -- One that is a table goes as its text if there is no room for both.
        local shown = select(2, pcall(other.fail_with_code, 600000))
        assert(type(shown) == 'string' and #shown == 600001)
        -- What waits for one worker takes the room of another.
        task.spawn(one.wait)
        task.wait(0.05)
        local queued = task.spawn(one.count, text)
        why(other.echo, text)
        coroutine.close(queued)
        assert(other.echo(text) == text)
        open_gate()
        -- Nothing is lost.
        for _ = 1, 20 do assert(select(2, other.echo(text)) == text) end";
    let (notes, result) = run_in(&mut vm, source);
    assert_eq!(result, Ok(()));
    let full = "the values on their way between a script and its workers can have 1 MiB together: wait for some calls first;";
    assert_eq!(notes.matches(full).count(), 8, "{notes}");
}

/// The first still has the name of the script when the second starts.
#[test]
fn a_worker_that_nobody_can_call_gives_back_its_copies_for_the_next() {
    let mut vm = worker_vm().unwrap();
    vm.add_workers(
        WorkerLimits {
            copied_bytes: 1 << 20,
            ..ONE_WORKER
        },
        worker_vm,
    );
    let name = CString::new(format!("@{}", "x".repeat(600_000))).unwrap();
    let source = format!("{PRELUDE} for _ = 1, 5 do vm.create('./echo').count() end");
    assert_eq!(vm.run(&name, source.as_bytes()), Ok(()));
}

/// `debug.info` gives a script the functions that run in a coroutine that it knows.
#[test]
fn a_module_can_do_no_harm_with_functions_of_its_worker() {
    let source = "note(tostring(select(2, pcall(vm.create('./echo').pry))))";
    assert_eq!(notes(source), "fail");
}

mod ends;
