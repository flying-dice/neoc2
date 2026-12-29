//! What `requirements/features/020-run-a-module-in-another-vm.feature` cannot show from outside.

use std::{
    cell::RefCell,
    env, io,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Barrier, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use crate::{
    Coded, Error, Everything, Files, Limits, Module, State, Vm, task_functions,
    tests::ALLOCATIONS_LEFT, values::CannotCopy, vm_functions,
};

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
        functions: vm_functions,
        modules: Vec::new,
        refused: Vec::new,
        methods_of: None,
    },
];

/// One module, for every test.
const SHOP: &str = "
local task = require('@neoc/task')
local missing = 0
local kept = {}
return {
    same = function(...) return ... end,
    change = function(bytes) buffer.writeu8(bytes, 0, 99) return bytes end,
    fail = function(problem) error(problem, 0) end,
    results = function() return print end,
    many = function() return table.unpack(table.create(7998, 1)) end,
    meet = meet,
    grow = function() local all = {} while true do table.insert(all, buffer.create(100000)) end end,
    wait = function() task.wait(0.05) end,
    has_clean_globals = function() return next_call == nil and ready == nil end,
    late = function() task.wait(0.05) return table.unpack(table.create(50, buffer.create(60000))) end,
    expect = function(value, bytes, size)
        if value ~= 5 or buffer.len(bytes) ~= size then missing += 1 end
        task.wait()
    end,
    missing = function() return missing end,
    forget = function()
        -- Whoever keeps the function that runs a call does not keep the call.
        KEPT = debug.info(2, 'f')
        task.delay(0.01, collect)
        coroutine.yield()
    end,
    close = function()
        task.defer(coroutine.close, coroutine.running())
        coroutine.yield()
    end,
    create = function(path) return require('@neoc/vm').create(path).same(5) end,
    fail_in_rust = fail_in_rust,
    fail_with_a_number = function(number, is_refused)
        -- A text as long as that of the number stays, so that with each call a page of such texts is fuller.
        table.insert(kept, string.format('%05d', #kept))
        if is_refused then refuse_after(0) end
        error(number, 0)
    end,
    hold = hold,
    hold_and_wait_in_another = function()
        hold()
        require('@neoc/vm').create('./shop').wait_until_released_later()
        while not is_waiting() do task.wait(0.001) end
    end,
    wait_until_released_later = function() task.defer(wait_until_released) end,
    start = function() task.delay(0.02, done) end,
    done = done,
    block_later = function() task.defer(block) end,
    refuse_after = refuse_after,
    keep = function(count) for _ = 1, count do table.insert(kept, coroutine.create(print)) end end,
    keep_running = function() task.spawn(function() while not is_over() do task.wait(0.05) end end) end,
    start_in_another = function() require('@neoc/vm').create('./shop').start() end,
    fail_deeply = function()
        local function fail(depth) if depth > 0 then fail(depth - 1) end error({}, 0) end
        task.wait()
        fail(9000)
    end,
    call_what_is_below = function() return 42, pcall(debug.info(2, 'f'), 1) end,
    trace = function() return debug.traceback() end,
}";

/// Has started something before it fails, which must not hold up the end.
const BROKEN: &str = "require('@neoc/task').delay(3600, error) error('sold out')";

/// Cannot tell the name of its function, because that is too large to copy.
const TOO_LARGE: &str = "require('@neoc/task').delay(3600, error) return { [string.rep('x', 4 * 1024 * 1024)] = print }";

struct Shop;

impl Files for Shop {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(Path::new("/").join(name))
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.to_owned()
    }

    fn real_path(&self, file: &Path) -> Option<PathBuf> {
        self.read(file).is_ok().then(|| file.to_owned())
    }

    fn is_directory(&self, path: &Path) -> bool {
        path == Path::new("/")
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        match file.to_str() {
            Some("/shop.luau") => Ok(SHOP.into()),
            Some("/broken.luau") => Ok(BROKEN.into()),
            Some("/too_large.luau") => Ok(TOO_LARGE.into()),
            Some("/broken_in_rust.luau") => Ok("fail_in_rust()".into()),
            _ => Err(io::ErrorKind::NotFound.into()),
        }
    }

    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
}

fn collect(state: State<'_>) -> crate::Returned<'_> {
    state.collect();
    state.return_nothing()
}

fn fail_in_rust() -> Result<(), Coded> {
    Err(Coded::new(&io::Error::other("no pears"), "sold_out"))
}

/// Returns once two threads have called it.
fn meet() {
    static BOTH: Barrier = Barrier::new(2);
    BOTH.wait();
}

fn vm() -> Vm {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Shop, MODULES, Everything).unwrap();
    vm.register(c"collect", collect).unwrap();
    vm.offer(c"meet", meet).unwrap();
    vm.offer(c"fail_in_rust", fail_in_rust).unwrap();
    vm
}

fn vm_with_children() -> Vm {
    let mut vm = vm();
    vm.add_child_vms(|| Ok(vm_with_children()));
    vm
}

fn run(vm: &mut Vm, source: &str) -> Result<(), Error> {
    let start = "local task, create = require('@neoc/task'), require('@neoc/vm').create\n";
    vm.run(c"@/main.luau", format!("{start}{source}").as_bytes())
}

#[test]
fn values_are_copied_as_in_lute() {
    run(
        &mut vm_with_children(),
        "local shop = create('./shop')
        local function check(...)
            assert(select('#', shop.same(...)) == select('#', ...))
            for place, value in { shop.same(...) } do assert(value == select(place, ...)) end
        end
        check()
        check(nil, true, nil, false, -0.5, 1 / 0, '', 'a\\0\\xff', vector.create(1.5, -2, 3))
        -- As in Lute, those at the end are lost if the last one is `nil`.
        assert(select('#', shop.same(nil, nil)) == 0)
        assert(select('#', shop.same(1, nil, 2, nil)) == 3)
        check(table.unpack(table.create(7900, 1)))

        local copy = shop.same(table.freeze(setmetatable({ 1, nil, { 'x' }, [vector.one] = 2, [{ 7 }] = {} }, {})))
        assert(copy[1] == 1 and copy[3][1] == 'x' and copy[vector.one] == 2)
        assert(getmetatable(copy) == nil and not table.isfrozen(copy))
        for key, value in copy do
            if type(key) == 'table' then assert(key[1] == 7 and next(value) == nil) end
        end
        -- One table in two places is no circle.
        local twice = {}
        copy = shop.same({ twice, twice })
        assert(copy[1] and copy[2] and copy[1] ~= copy[2])

        local bytes = buffer.fromstring('pears')
        assert(buffer.tostring(shop.change(bytes)) == 'cears')
        assert(buffer.tostring(bytes) == 'pears' and buffer.len(shop.same(buffer.create(0))) == 0)",
    )
    .unwrap();
}

#[test]
fn what_cannot_be_copied_is_an_error_and_changes_nothing() {
    run(
        &mut vm_with_children(),
        "local shop = create('./shop')
        local circle = {}
        circle[1] = { circle }
        local deep = {}
        for _ = 1, 50000 do deep = { deep } end
        local many = {}
        for _ = 1, 64 do many = { many, many } end
        local short = {}
        for number = 1, 40000 do short[number] = 'pear' .. number end
        local long = table.create(1000, string.rep('x', 1000000))
        for _, value in { short, long, print, coroutine.running(), newproxy(), circle, deep, { [print] = 1 }, many } do
            local is_ok, problem = pcall(shop.same, 1, value)
            assert(not is_ok and problem == 'Failed to copy arguments between VMs', problem)
            is_ok, problem = pcall(function() shop.same(value) end)
            assert(problem == '/main.luau:15: Failed to copy arguments between VMs', problem)
        end
        -- Results too, and also if there are more than the stack has room for.
        local is_ok, problem = pcall(shop.many)
        assert(not is_ok and problem == 'Failed to copy arguments between VMs', problem)
        assert(not pcall(shop.results) and shop.same(4) == 4)",
    )
    .unwrap();
}

#[test]
fn an_error_in_a_call_is_a_text_for_the_caller() {
    run(
        &mut vm_with_children(),
        "local shop = create('./shop')
        local function check(fail, problem, expected)
            local is_ok, found = pcall(fail, problem)
            assert(not is_ok and found == expected, found)
        end
        check(shop.fail, 'no\\0pears\\xff', 'no\\0pears\\xff')
        check(shop.fail, 5, '5')
        check(shop.fail, {}, 'cross-VM call failed')
        check(shop.fail, nil, 'cross-VM call failed')
        check(shop.fail_deeply, nil, 'cross-VM call failed')",
    )
    .unwrap();
}

/// For scripts it is a table. It has no line if no script calls the function.
#[test]
fn an_error_of_rust_is_a_text_for_the_caller() {
    run(
        &mut vm_with_children(),
        "local is_ok, problem = pcall(create('./shop').fail_in_rust)
        assert(not is_ok and problem == 'no pears', problem)
        is_ok, problem = pcall(function() create('./broken_in_rust') end)
        assert(problem == '/main.luau:4: Failed to spawn, target module error: /broken_in_rust.luau:1: no pears[C] function fail_in_rust\\n/broken_in_rust.luau:1\\n\\nstacktrace:\\n', problem)",
    )
    .unwrap();
}

#[test]
fn two_vms_run_at_the_same_time() {
    run(
        &mut vm_with_children(),
        "task.spawn(create('./shop').meet)
        create('./shop').meet()",
    )
    .unwrap();
}

#[test]
fn a_vm_can_create_others() {
    run(
        &mut vm_with_children(),
        "assert(create('./shop').create('./shop') == 5)",
    )
    .unwrap();
}

/// However deep that is, and whether the script has failed, or let go of the VM.
#[test]
fn what_another_vm_has_started_goes_on_to_its_end() {
    static DONE: AtomicUsize = AtomicUsize::new(0);
    fn vm_that_counts() -> Result<Vm, Error> {
        let mut vm = vm();
        vm.offer(c"done", || {
            DONE.fetch_add(1, Ordering::Relaxed);
        })?;
        vm.add_child_vms(vm_that_counts);
        Ok(vm)
    }

    for (source, error) in [
        ("create('./shop').start()", None),
        ("create('./shop').start_in_another()", None),
        ("create('./shop').start() error('own', 0)", Some("own")),
        ("create('./shop').start() collect()", None),
    ] {
        DONE.store(0, Ordering::Relaxed);
        let mut vm = vm_that_counts().unwrap();
        assert_eq!(run(&mut vm, source).err().as_deref(), error, "{source}");
        drop(vm);
        assert_eq!(DONE.load(Ordering::Relaxed), 1, "{source}");
    }
}

#[test]
fn a_function_can_do_no_harm_with_what_calls_it() {
    run(
        &mut vm_with_children(),
        "local result, is_ok, problem = create('./shop').call_what_is_below()
        assert(result == 42 and not is_ok and problem == 'a call expected', problem)",
    )
    .unwrap();
}

#[test]
fn a_function_has_its_name_and_runs_below_nothing_of_ours() {
    run(
        &mut vm_with_children(),
        "local trace = create('./shop').trace
        collect()
        assert(debug.info(trace, 'n') == 'trace')
        local lines = trace()
        assert(string.match(lines, '^/shop.luau:%d+ function trace\\n$'), lines)",
    )
    .unwrap();
}

/// A host can keep the VM of the script.
#[test]
fn the_end_of_a_run_releases_its_vms_and_dropping_the_vm_waits_for_them() {
    static OPEN: AtomicUsize = AtomicUsize::new(0);
    thread_local!(static THREAD: Open = Open::new(&OPEN));

    let mut vm = vm();
    vm.add_child_vms(|| {
        THREAD.with(|_| ());
        Ok(self::vm())
    });
    run(&mut vm, "create('./shop') create('./shop').wait()").unwrap();
    while OPEN.load(Ordering::Relaxed) > 0 {
        thread::sleep(Duration::from_millis(1));
    }
    run(&mut vm, "assert(create('./shop').same(3) == 3)").unwrap();
    drop(vm);
    assert_eq!(OPEN.load(Ordering::Relaxed), 0);
}

/// Counts threads.
struct Open(&'static AtomicUsize);

impl Open {
    fn new(count: &'static AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Self(count)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// As in Lute, whose function for this returns all that has come onto the stack of its call.
#[test]
fn a_call_also_returns_what_others_gave_to_its_coroutine() {
    let source = "
        local same = create('./shop').same
        local got = {}
        local caller = task.spawn(function() got = { same() } end)
        task.defer(caller, 'a')
        task.resume(caller, 'b')
        assert(table.concat(got, ' ') == 'a b')";
    run(&mut vm_with_children(), source).unwrap();
}

/// The other VM is busy until nothing is left of its functions here.
#[test]
fn a_call_that_was_closed_runs_all_the_same() {
    static DONE: AtomicUsize = AtomicUsize::new(0);
    static IS_COLLECTED: AtomicBool = AtomicBool::new(false);

    let mut vm = vm();
    vm.offer(c"set_collected", || {
        IS_COLLECTED.store(true, Ordering::Relaxed)
    })
    .unwrap();
    vm.add_child_vms(|| {
        let mut vm = self::vm();
        vm.offer(c"done", || {
            DONE.fetch_add(1, Ordering::Relaxed);
        })?;
        vm.offer(c"block", || {
            let start = Instant::now();
            while !IS_COLLECTED.load(Ordering::Relaxed) && start.elapsed().as_secs() < 20 {
                thread::sleep(Duration::from_millis(1));
            }
        })?;
        Ok(vm)
    });
    let source = "
        local function start()
            local shop = create('./shop')
            shop.block_later()
            coroutine.close(task.spawn(shop.done))
        end
        start()
        collect()
        collect()
        set_collected()";
    run(&mut vm, source).unwrap();
    drop(vm);
    assert_eq!(DONE.load(Ordering::Relaxed), 1);
}

/// Whatever step of the call that is, and at once. The other VM still has something to do, so it can take long until Luau collects a call there that nothing goes on with.
#[test]
fn a_caller_gets_an_answer_if_the_other_vm_has_no_memory_for_it() {
    static IS_OVER: AtomicBool = AtomicBool::new(false);

    let mut vm = vm();
    vm.add_child_vms(|| {
        let mut vm = self::vm();
        vm.offer(c"is_over", || IS_OVER.load(Ordering::Relaxed))?;
        vm.offer(c"refuse_after", |allocations: u32| {
            ALLOCATIONS_LEFT.set(Some(allocations));
        })?;
        vm.report_failed_tasks(|_| ());
        Ok(vm)
    });
    let source = "
        local value = {}
        for size = 2000, 2010 do table.insert(value, { string.rep('x', size), buffer.create(size) }) end
        local refused, slowest = 0, 0
        for allocations = 0, 40 do
            local shop = create('./shop')
            shop.keep_running()
            shop.refuse_after(allocations)
            for _ = 1, 3 do
                if not pcall(shop.same, value, value, 5) then refused += 1 end
            end
        end
        -- Luau asks for memory for many small values at once. So what is refused here depends on how many there are, and is the coroutine of the call at times.
        for count = 0, 80, 2 do
            local shop = create('./shop')
            shop.keep_running()
            shop.keep(count)
            shop.refuse_after(0)
            for _ = 1, 3 do
                local start = os.clock()
                pcall(shop.same)
                slowest = math.max(slowest, os.clock() - start)
            end
        end
        assert(refused > 5, refused)
        assert(slowest < 10, slowest)";
    let result = run(&mut vm, source);
    // Also if it has failed before, or else the end of the VM would wait for the others.
    IS_OVER.store(true, Ordering::Relaxed);
    result.unwrap();
}

/// Luau makes a text of the number for the caller. It asks for memory for many small texts at once, so it is refused only for the call that finds
/// no room, which `fail_with_a_number` brings about. The test has a thread of its own, so that a caller that is left waiting fails it instead of
/// holding it up.
#[test]
fn a_number_reaches_the_caller_or_that_there_was_no_memory_for_it() {
    static IS_OVER: AtomicBool = AtomicBool::new(false);
    let source = "
        local function open()
            local shop = create('./shop')
            -- So that the other VM does not soon collect a call that nothing goes on with, which would answer it.
            shop.keep_running()
            return shop
        end
        local shop, refused = open(), 0
        for number = 20000, 23000 do
            local is_ok, problem = pcall(shop.fail_with_a_number, number, true)
            assert(not is_ok)
            if problem ~= tostring(number) then
                assert(problem == 'not enough memory', `{number}: {problem}`)
                refused += 1
            end
            -- If nothing was refused yet, this or the call of it can be.
            pcall(shop.refuse_after, 1000000)
            local is_usable, value = pcall(shop.same, 5)
            if is_usable then
                assert(value == 5, `{number}: {value}`)
            else
                -- What was refused was for the other VM itself, which has ended with that.
                assert(value == 'nothing in the other VM goes on with this call', `{number}: {value}`)
                shop = open()
            end
        end
        assert(refused > 0, 'nothing was refused')";

    let (done, is_done) = mpsc::channel();
    let caller = thread::Builder::new().stack_size(Vm::STACK_SIZE);
    let started = caller.spawn(move || {
        let mut vm = vm();
        vm.add_child_vms(|| {
            let mut vm = self::vm();
            vm.offer(c"is_over", || IS_OVER.load(Ordering::Relaxed))?;
            vm.offer(c"refuse_after", |allocations: u32| {
                ALLOCATIONS_LEFT.set(Some(allocations));
            })?;
            vm.report_failed_tasks(|_| ());
            Ok(vm)
        });
        let result = run(&mut vm, source);
        // Also if it has failed, or else the end of the VM would wait for the others.
        IS_OVER.store(true, Ordering::Relaxed);
        drop(vm);
        done.send(result).unwrap();
    });
    started.unwrap();
    let result = is_done.recv_timeout(Duration::from_secs(120));
    result.expect("the caller did not end").unwrap();
}

/// One holds what the other waits for, and Luau can collect them in any order.
#[test]
fn vms_that_wait_for_each_other_can_be_collected() {
    static IS_RELEASED: AtomicBool = AtomicBool::new(false);
    static IS_WAITING: AtomicBool = AtomicBool::new(false);
    struct Held;
    impl Drop for Held {
        fn drop(&mut self) {
            IS_RELEASED.store(true, Ordering::Relaxed);
        }
    }
    thread_local!(static HELD: RefCell<Option<Held>> = const { RefCell::new(None) });
    fn wait_until_released() {
        IS_WAITING.store(true, Ordering::Relaxed);
        while !IS_RELEASED.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(1));
        }
    }

    for order in ["wait() hold()", "hold() wait()"] {
        IS_RELEASED.store(false, Ordering::Relaxed);
        IS_WAITING.store(false, Ordering::Relaxed);
        let mut vm = vm();
        vm.offer(c"wait_until_released", wait_until_released)
            .unwrap();
        vm.offer(c"is_waiting", || IS_WAITING.load(Ordering::Relaxed))
            .unwrap();
        vm.add_child_vms(|| {
            let mut vm = self::vm();
            vm.offer(c"hold", || HELD.set(Some(Held)))?;
            vm.offer(c"wait_until_released", wait_until_released)?;
            Ok(vm)
        });
        let source = format!(
            "local function wait()
                create('./shop').wait_until_released_later()
                while not is_waiting() do task.wait(0.001) end
            end
            local function hold() create('./shop').hold() end
            {order}
            collect()
            wait_until_released()"
        );
        run(&mut vm, &source).unwrap();
    }
}

/// The one in the middle has a thread local that the last one waits for.
#[test]
fn a_vm_waits_for_others_only_after_its_thread_is_gone() {
    static IS_RELEASED: AtomicBool = AtomicBool::new(false);
    static IS_WAITING: AtomicBool = AtomicBool::new(false);
    struct Held;
    impl Drop for Held {
        fn drop(&mut self) {
            IS_RELEASED.store(true, Ordering::Relaxed);
        }
    }
    thread_local!(static HELD: RefCell<Option<Held>> = const { RefCell::new(None) });
    fn wait_until_released() {
        IS_WAITING.store(true, Ordering::Relaxed);
        while !IS_RELEASED.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(1));
        }
    }
    fn middle() -> Result<Vm, Error> {
        let mut vm = vm();
        vm.offer(c"hold", || HELD.set(Some(Held)))?;
        vm.offer(c"wait_until_released", wait_until_released)?;
        vm.offer(c"is_waiting", || IS_WAITING.load(Ordering::Relaxed))?;
        vm.add_child_vms(middle);
        Ok(vm)
    }

    let mut vm = vm();
    vm.add_child_vms(middle);
    run(&mut vm, "create('./shop').hold_and_wait_in_another()").unwrap();
    drop(vm);
    assert!(IS_RELEASED.load(Ordering::Relaxed));
}

#[test]
fn a_vm_ends_once_nothing_can_call_it() {
    static OPEN: AtomicUsize = AtomicUsize::new(0);
    thread_local!(static THREAD: Open = Open::new(&OPEN));

    let mut vm = vm();
    vm.offer(c"count", || OPEN.load(Ordering::Relaxed)).unwrap();
    vm.add_child_vms(|| {
        THREAD.with(|_| ());
        Ok(self::vm())
    });
    run(
        &mut vm,
        "local same = create('./shop').same
        create('./shop')
        assert(count() == 2)
        -- Luau does not wait for the end of its thread.
        local function collect_until(expected)
            collect()
            for _ = 1, 1000 do
                if count() == expected then return end
                task.wait(0.005)
            end
            error(count())
        end
        collect_until(1)
        assert(same(3) == 3)
        same = nil
        -- A call that waits keeps it.
        local call = task.spawn(create('./shop').wait)
        collect_until(1)
        coroutine.close(call)
        call = nil
        collect_until(0)
        local is_ok, problem = pcall(function() create('./broken') end)
        assert(not is_ok and string.find(problem, 'sold out'))
        collect_until(0)",
    )
    .unwrap();
}

/// It has globals of its own.
#[test]
fn a_module_does_not_reach_what_runs_it() {
    run(
        &mut vm_with_children(),
        "assert(create('./shop').has_clean_globals())",
    )
    .unwrap();
}

#[test]
fn a_call_can_be_cancelled() {
    run(
        &mut vm_with_children(),
        "local shop = create('./shop')
        local call = task.spawn(shop.late)
        task.wait(0.01)
        coroutine.close(call)
        task.wait(0.1)
        assert(shop.same(3) == 3)",
    )
    .unwrap();
}

/// At any moment: before the other VM takes the call, while it copies the arguments, and while the function runs. Others wait behind it.
#[test]
fn a_closed_call_runs_with_its_arguments_or_not_at_all() {
    run(
        &mut vm_with_children(),
        "local shop = create('./shop')
        for _, bytes in { 0, 1000000 } do
            local value = buffer.create(bytes)
            for turn = 1, 1500 do
                local calls = {}
                for place = 1, 3 do calls[place] = task.spawn(shop.expect, 5, value, bytes) end
                for _ = 1, turn % 300 * 10 do end
                coroutine.close(calls[turn % 3 + 1])
                if turn % 2 == 0 then task.wait() end
                for _, call in calls do coroutine.close(call) end
            end
        end
        -- It still answers, and no function got other arguments.
        assert(shop.missing() == 0, shop.missing())",
    )
    .unwrap();
}

/// Luau looks through all places of a table for what is in it, which would take minutes if that happened each time.
#[test]
fn a_table_that_occurs_many_times_is_looked_through_once() {
    let began = Instant::now();
    run(
        &mut vm_with_children(),
        "local same = create('./shop').same
        local copy = same(table.create(5000, table.create(10000000)))
        assert(#copy == 5000 and next(copy[5000]) == nil and copy[1] ~= copy[2])

        local pears = { name = 'pears', { 'box' } }
        copy = same({ pears, pears, { pears } }, pears)
        for _, found in { copy[1], copy[2], copy[3][1] } do
            assert(found.name == 'pears' and found[1][1] == 'box' and #found == 1)
        end",
    )
    .unwrap();
    assert!(began.elapsed() < Duration::from_secs(10));
}

/// Also if the thread is not gone yet.
#[test]
fn a_vm_that_panics_as_it_starts_is_an_error() {
    static HAS_RETURNED: AtomicBool = AtomicBool::new(false);
    struct Waits;
    impl Drop for Waits {
        fn drop(&mut self) {
            while !HAS_RETURNED.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(1));
            }
        }
    }
    thread_local!(static WAITS: Waits = const { Waits });

    let mut vm = vm();
    vm.offer(c"returned", || HAS_RETURNED.store(true, Ordering::Relaxed))
        .unwrap();
    vm.add_child_vms(|| {
        WAITS.with(|_| ());
        panic!("this test panics on purpose")
    });
    run(
        &mut vm,
        "local is_ok, problem = pcall(create, './shop')
        returned()
        assert(not is_ok and string.find(problem, 'the other VM has ended'), problem)",
    )
    .unwrap();
}

#[test]
fn a_module_that_does_not_load_leaves_nothing_running() {
    let started = "Failed to spawn, target module error: /broken.luau:1: sold out[C] function error\n/broken.luau:1\n\nstacktrace:\n";
    for (module, problem) in [("broken", started), ("too_large", CannotCopy::TEXT)] {
        let source = format!("create('./{module}')");
        let error = run(&mut vm_with_children(), &source).unwrap_err();
        assert_eq!(error, format!("/main.luau:2: {problem}"));
    }
}

#[test]
fn create_needs_a_script_that_calls_it() {
    run(
        &mut vm_with_children(),
        "for _, call in { pcall, coroutine.wrap(pcall), function(...) return coroutine.resume(coroutine.create(create), select(2, ...)) end } do
            local is_ok, problem = call(create, './shop')
            assert(not is_ok and problem == 'Failed to spawn, target module error: require is not supported in this context\\nstacktrace:\\n', problem)
        end",
    )
    .unwrap();
}

#[test]
fn an_error_that_is_a_number_arrives_as_its_text() {
    run(
        &mut vm_with_children(),
        "local shop = create('./shop')
        local is_ok, problem = pcall(shop.fail_with_a_number, 12345)
        assert(not is_ok and problem == '12345', problem)",
    )
    .unwrap();
}

#[test]
fn a_call_that_nothing_goes_on_with_is_an_error() {
    for call in ["forget", "close"] {
        let source = format!("create('./shop').{call}()");
        let error = run(&mut vm_with_children(), &source).unwrap_err();
        assert_eq!(
            error, "nothing in the other VM goes on with this call",
            "{call}"
        );
    }
}

/// It ends the process, so the test starts itself again.
#[test]
fn a_panic_in_the_report_of_a_vm_ends_the_process() {
    const IS_STARTED_AGAIN: &str = "LUAU_VM_TEST_PANICS_IN_REPORT";
    if env::var_os(IS_STARTED_AGAIN).is_none() {
        let output = Command::new(env::current_exe().unwrap())
            .args(["--exact", "--nocapture"])
            .arg("child::tests::a_panic_in_the_report_of_a_vm_ends_the_process")
            .env(IS_STARTED_AGAIN, "yes")
            .output()
            .unwrap();
        let shown = String::from_utf8_lossy(&output.stderr);
        assert!(shown.contains("this report panics on purpose"), "{shown}");
        assert!(!shown.contains("the creator went on"), "{shown}");
        assert!(!output.status.success());
        return;
    }
    let mut vm = vm();
    vm.add_child_vms(|| {
        let mut vm = self::vm();
        vm.limit(Limits {
            memory: Some(4 << 20),
            ..Limits::default()
        });
        vm.report_failed_tasks(|_| panic!("this report panics on purpose"));
        Ok(vm)
    });
    let _ = run(&mut vm, "create('./shop').grow()");
    drop(vm);
    eprintln!("the creator went on");
}

#[test]
fn a_vm_that_ends_by_itself_reports_why() {
    static REPORTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut vm = vm();
    vm.add_child_vms(|| {
        let mut vm = self::vm();
        vm.limit(Limits {
            memory: Some(4 << 20),
            ..Limits::default()
        });
        vm.report_failed_tasks(|error| REPORTS.lock().unwrap().push(error.to_owned()));
        Ok(vm)
    });
    run(
        &mut vm,
        "local shop = create('./shop')
        local is_ok, problem = pcall(shop.grow)
        assert(not is_ok and problem == 'not enough memory', problem)
        is_ok, problem = pcall(shop.same)
        assert(not is_ok and problem == 'nothing in the other VM goes on with this call', problem)",
    )
    .unwrap();
    drop(vm);
    let reports = REPORTS.lock().unwrap();
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(
        reports[0].ends_with("needs more memory than its limit of 4 MiB"),
        "{reports:?}"
    );
}

#[test]
fn create_needs_a_host_that_offers_it_without_limits() {
    let error_with = |vm: &mut Vm| run(vm, "create('./shop')").unwrap_err();

    let mut vm = vm();
    assert_eq!(
        error_with(&mut vm),
        "/main.luau:2: this program has no VMs to create"
    );

    vm.add_child_vms(|| Err("no more rooms".into()));
    assert_eq!(error_with(&mut vm), "/main.luau:2: no more rooms");

    let limits = [
        Limits {
            time: Some(Duration::from_secs(60)),
            ..Limits::default()
        },
        Limits {
            memory: Some(64 << 20),
            ..Limits::default()
        },
    ];
    for limit in limits {
        vm.limit(limit);
        assert_eq!(
            error_with(&mut vm),
            "/main.luau:2: a script with limits cannot create a VM"
        );
    }
}
