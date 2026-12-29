//! What a request does to itself and to everything beside it when its time is up.

use std::{
    thread,
    time::{Duration, Instant},
};

use crate::{
    Limits, Vm,
    tasks::tests::{offer_marks, run_in, vm},
};

/// Long enough for loading modules under Valgrind on a busy machine.
const LIMIT: Duration = Duration::from_millis(200);

/// Also gives scripts `request(name, f, waited)`, which notes how the request `name` was stopped. They start in a turn of their own, because loading modules takes long under Valgrind.
fn run(vm: &mut Vm, source: &str) -> (String, Result<(), crate::Error>) {
    let request = "local requests = require('@neoc/requests')
        local function request(name, f, waited) return requests.spawn(f, function(why) note(name .. ': ' .. why) end, waited) end task.wait() ";
    run_in(vm, &(request.replace('\n', " ") + source))
}

fn limited_vm() -> Vm {
    let mut vm = vm();
    vm.limit(Limits {
        request: Some(LIMIT),
        ..Limits::default()
    });
    vm
}

fn notes(source: &str) -> String {
    let (notes, result) = run(&mut limited_vm(), source);
    assert_eq!(result, Ok(()), "{source}");
    notes
}

const TOO_LONG: &str = "the request takes longer than its limit of 200ms";

/// Luau asks nothing on its own before its C code calls a function.
#[test]
fn no_rust_function_starts_once_a_request_is_late() {
    for slow in [
        "local c = coroutine.create(function() end) coroutine.finally(c, mark) coroutine.finally(c, stop)
        coroutine.resume(c)",
        "xpcall(function() stop() while true do end end, mark)",
    ] {
        let mut vm = limited_vm();
        offer_marks(&mut vm, |_| thread::sleep(2 * LIMIT));
        let source = format!("request('slow', function() {slow} end)");
        let (notes, result) = run(&mut vm, &source.replace('\n', " "));
        assert_eq!(result, Ok(()), "{slow}");
        assert_eq!(notes, format!("slow: main.luau:1: {TOO_LONG}"), "{slow}");
    }
}

#[test]
fn a_late_request_is_stopped_and_the_others_go_on() {
    for (place, slow) in [
        ("main.luau:1: ", "while true do end"),
        ("main.luau:1: ", "while true do pcall(error) end"),
        (
            "main.luau:1: ",
            "pcall(function() while true do end end) note('on')",
        ),
        (
            "main.luau:1: ",
            "coroutine.resume(coroutine.create(function() while true do end end)) note('on')",
        ),
        (
            "main.luau:1: ",
            "task.spawn(function() while true do end end) note('on')",
        ),
        (
            "main.luau:1: ",
            "coroutine.finally(coroutine.running(), function() note('on') end) while true do end",
        ),
        ("main.luau:1: ", "task.wait() while true do end"),
        ("main.luau:1: ", "echo(1, 'tea') while true do end"),
        ("", "never() note('on')"),
        ("", "pcall(never) note('on')"),
        ("", "task.wait(60) note('on')"),
        ("", "coroutine.yield() note('on')"),
        (
            "",
            "task.spawn(never) task.delay(60, note, 'on') task.wait(60)",
        ),
    ] {
        let source = format!(
            "request('slow', function() {slow} end)
            task.wait(0.1)
            request('quick', function() task.wait(0.04) note('quick') end)
            task.wait(0.4)
            note(running())
            request('next', function() task.wait(0.1) note('next') end)"
        );
        let expected = format!("quick slow: {place}{TOO_LONG} 0 next");
        let notes = notes(&source);
        // It holds up the thread if it is busy, so the quick one can only start after it.
        let slow_first = format!("slow: {place}{TOO_LONG} quick 0 next");
        assert!(notes == expected || notes == slow_first, "{slow}: {notes}");
    }
}

/// Its time can be up in a turn or between two.
#[test]
fn a_request_that_always_has_a_turn_is_stopped() {
    for endless in ["task.wait()", "task.deferSelf()"] {
        let source = format!("request('endless', function() while true do {endless} end end)");
        let notes = notes(&source);
        assert!(notes.ends_with(TOO_LONG), "{notes}");
    }
}

/// Then its error is not the end of the script.
#[test]
fn a_failure_after_a_stopped_request_does_not_hide_that() {
    let source = "
        task.defer(function() error('no pears') end)
        request('slow', function() while true do end end)";
    assert_eq!(
        notes(source),
        format!("!main.luau:2: no pears slow: main.luau:3: {TOO_LONG}")
    );
}

#[test]
fn the_time_that_a_request_has_waited_counts() {
    let source = "
        request('waited', function() task.wait(0.12) note('on') end, 0.15)
        request('fresh', function() task.wait(0.12) note('fresh') end)";
    assert_eq!(notes(source), format!("waited: {TOO_LONG} fresh"));
}

/// Not even its first instruction runs, which no alarm could promise.
#[test]
fn one_that_has_waited_too_long_never_starts() {
    for waited in ["0.2", "60", "1e18"] {
        let source = format!(
            "local state = 'untouched'
            request('late', function() state = 'started' end, {waited})
            request('next', function() task.wait(0.05) note('next ' .. state) end)"
        );
        assert_eq!(
            notes(&source),
            format!("late: {TOO_LONG} next untouched"),
            "{waited}"
        );
    }
}

#[test]
fn a_request_never_ends_before_one_that_started_earlier() {
    let source = "
        request('first', function() task.wait(0.1) note('first') end)
        request('second', function() task.wait(0.05) note('second') never() end, 0.17)";
    assert_eq!(notes(source), format!("second first second: {TOO_LONG}"));
}

#[test]
fn the_time_waited_is_a_number_of_seconds() {
    for waited in [
        "-1",
        "0 / 0",
        "math.huge",
        "-math.huge",
        "1e300",
        "'1'",
        "true",
    ] {
        let source = format!("request('bad', function() note('on') end, {waited})");
        let (notes, result) = run(&mut limited_vm(), &source);
        let error = "main.luau:1: the time waited must be a number of seconds, 0 or more";
        assert_eq!((&*notes, result), ("", Err(error.to_owned())), "{waited}");
    }
}

#[test]
fn each_request_has_a_time_of_its_own() {
    let source = "
        for i = 1, 5 do
            request(i, function() task.wait(0.16) note('done') end)
            task.wait(0.06)
        end
        request('last', never)";
    assert_eq!(
        notes(source),
        format!("done done done done done last: {TOO_LONG}")
    );
}

/// The one that starts them has a turn too, which must not take the blame.
#[test]
fn what_starts_requests_is_not_stopped_with_them() {
    let source = "
        for i = 1, 3 do request(i, function() while true do end end) end
        note('all started')";
    let stopped = |i| format!("{i}: main.luau:2: {TOO_LONG}");
    assert_eq!(
        notes(source),
        ["all started".to_owned(), stopped(1), stopped(2), stopped(3)].join(" ")
    );
}

/// As requests do that wait for the same thing, such as a lock written in Luau.
#[test]
fn a_request_that_another_one_wakes_stays_itself() {
    let source = "
        local waiting
        request('first', function()
            waiting = coroutine.running()
            coroutine.yield()
            note('woken')
            never()
        end)
        task.wait(0.07)
        request('second', function() task.defer(waiting) task.wait(0.17) note('second') end)";
    assert_eq!(notes(source), format!("woken first: {TOO_LONG} second"));
}

#[test]
fn what_a_finished_request_has_left_goes_on() {
    let source = "
        request('quick', function() task.spawn(function() task.wait(0.4) note('later') end) end)
        request('failed', function() task.delay(0.4, note, 'later') error('no pears') end)";
    assert_eq!(notes(source), "!main.luau:3: no pears later later");
}

#[test]
fn background_work_may_wait_but_not_be_busy() {
    let source = "
        task.spawn(function() for _ = 1, 4 do task.wait(0.1) end note('waited') end)
        task.defer(function() pcall(function() while true do end end) note('on') end)";
    assert_eq!(
        notes(source),
        "!main.luau:3: a task was busy for longer than its limit of 200ms waited"
    );
    // The script itself is such work.
    let (notes, result) = run(
        &mut limited_vm(),
        "task.delay(0.4, note, 'later') while true do end",
    );
    assert_eq!(result, Ok(()));
    assert_eq!(
        notes,
        "!main.luau:1: a task was busy for longer than its limit of 200ms later"
    );
}

#[test]
fn a_request_can_start_in_a_request() {
    let source = "
        request('outer', function()
            request('inner', never)
            task.wait(0.1)
            note('outer')
        end)";
    assert_eq!(notes(source), format!("outer inner: {TOO_LONG}"));
}

#[test]
fn without_a_limit_it_is_an_ordinary_task() {
    let source = "
        local task = request('any', function(...) note(select('#', ...)) task.wait(0.3) note('done') end, 60)
        note(coroutine.status(task))";
    let (notes, result) = run(&mut vm(), source);
    assert_eq!((&*notes, result), ("0 suspended done", Ok(())));
}

#[test]
fn the_other_limits_still_end_the_whole_script() {
    let mut vm = vm();
    for (limits, source, expected) in [
        (
            Limits {
                memory: Some(4 << 20),
                request: Some(Duration::from_secs(60)),
                ..Limits::default()
            },
            "request('other', never)
            request('greedy', function() local all = {} while true do pcall(table.insert, all, string.rep('x', 1000) .. #all) end end)",
            "main.luau:2: the script needs more memory than its limit of 4 MiB",
        ),
        (
            Limits {
                time: Some(Duration::from_millis(250)),
                request: Some(LIMIT),
                ..Limits::default()
            },
            "while true do local over = false requests.spawn(function() while true do end end, function() over = true end) repeat task.wait() until over end",
            "main.luau:1: the script takes longer than its limit of 250ms",
        ),
    ] {
        vm.limit(limits);
        let (notes, result) = run(&mut vm, source);
        assert_eq!((&*notes, result), ("", Err(expected.to_owned())));
        vm.limit(Limits::default());
        assert_eq!(run(&mut vm, "note('next')"), ("next".into(), Ok(())));
    }
}

/// Each request holds 1 MiB in locals of coroutines that the script keeps, and together they hold more than the memory limit.
#[test]
fn a_stopped_coroutine_that_the_script_keeps_holds_nothing() {
    let mut vm = vm();
    vm.limit(Limits {
        memory: Some(4 << 20),
        request: Some(LIMIT),
        ..Limits::default()
    });
    for (handler, then) in [
        // It is busy.
        (
            "local held = buffer.create(1048576) while buffer.len(held) > 0 do end",
            "",
        ),
        // A coroutine inside it is busy.
        (
            "local outer = buffer.create(524288)
            local busy = coroutine.create(function() local inner = buffer.create(524288) while buffer.len(inner) > 0 do end end)
            table.insert(kept, busy)
            coroutine.resume(busy)
            note(buffer.len(outer))",
            "",
        ),
        // It waits.
        (
            "local held = buffer.create(1048576) task.wait(60) note(buffer.len(held))",
            "",
        ),
        // Background work has resumed it.
        (
            "local held = buffer.create(1048576) coroutine.yield() while buffer.len(held) > 0 do end",
            "coroutine.resume(kept[#kept])",
        ),
    ] {
        let source = format!(
            "local kept = {{}}
            for i = 1, 6 do
                local over = false
                requests.spawn(function() table.insert(kept, coroutine.running()) {handler} end, function() over = true end)
                {then}
                repeat task.wait() until over
            end
            for _, stopped in kept do assert(coroutine.status(stopped) == 'dead') end
            note('all stopped')"
        );
        let (notes, result) = run(&mut vm, &source);
        assert_eq!(
            (&*notes, result),
            ("all stopped", Ok(())),
            "{handler}{then}"
        );
    }
}

/// `on_stopped` has the first turn after the stop, so everything is released by then. A request beside it keeps what it holds, and goes on.
#[test]
fn a_stopped_request_is_released_before_the_next_turn_and_others_keep_theirs() {
    // The other one has to be there at the stop. One that is busy holds it up until then.
    for (wait, before_other) in [
        ("while #held > 0 do end", ""),
        ("never() note(#held)", "task.wait(0.1)"),
    ] {
        let source = format!(
            "local kept, of_stopped, of_other = nil, setmetatable({{}}, {{ __mode = 'v' }}), setmetatable({{}}, {{ __mode = 'v' }})
            task.wait(0.05)
            requests.spawn(function()
                kept = coroutine.running()
                local held = {{ 'pears' }}
                of_stopped[1] = held
                {wait}
            end, function()
                -- Luau collects meanwhile. Without a wait, so this is still the first turn. Looking at what is released would keep it.
                for _ = 1, 500 do local _ = buffer.create(10000) end
                note(coroutine.status(kept))
                note(tostring(of_stopped[1]))
                note(of_other[1][1])
            end)
            {before_other}
            request('other', function()
                local held = {{ 'plums' }}
                of_other[1] = held
                task.wait(0.15)
                note('other ' .. held[1])
            end)"
        );
        assert_eq!(notes(&source), "dead nil plums other plums", "{wait}");
    }
}

/// The alarm of one that is over comes while a later one runs.
#[test]
fn alarms_for_what_is_over_stop_nobody() {
    let source = "
        for i = 1, 80 do
            local over = false
            request(i, function() echo(10, '') over = true end)
            local turns = 0
            while not over do turns += 1 if turns % 1000 == 0 then task.wait() end end
        end
        note('all over')";
    let start = Instant::now();
    assert_eq!(notes(source), "all over");
    assert!(start.elapsed() > 3 * LIMIT, "no alarm came");
}

/// What all of them use must stay, however often a request that is late uses it.
#[test]
fn a_late_request_leaves_the_coroutines_of_others_alone() {
    for start in ["", "task.wait()"] {
        let source = format!(
            "local next_number = coroutine.wrap(function() local n = 0 while true do n += 1 coroutine.yield(n) end end)
            next_number()
            request('late', function() {start} while true do next_number() end end)
            task.wait(0.3)
            request('next', function() note(if next_number() > 2 then 'works' else 'new') end)"
        );
        assert_eq!(
            notes(&source),
            format!("late: main.luau:3: {TOO_LONG} works")
        );
    }
}

#[test]
fn what_a_request_calls_of_others_ends_too() {
    let source = "
        local endless = coroutine.wrap(function() coroutine.yield() while true do end end)
        endless()
        request('late', function() endless() end)";
    assert_eq!(notes(source), format!("late: {TOO_LONG}"));
}

/// Nor can another request make it go on, before the loop has stopped it or after that.
#[test]
fn nothing_wakes_a_stopped_request() {
    let first = "local waiting
        request('first', function() waiting = coroutine.running() coroutine.yield() note('on') end) ";
    let after = "task.wait(0.3)
        request('second', function()
            note(tostring(coroutine.resume(waiting)))
            note(coroutine.status(waiting))
        end)";
    assert_eq!(
        notes(&(first.to_owned() + after)),
        format!("first: {TOO_LONG} false dead")
    );
    let before = "task.wait(0.1)
        request('second', function()
            local start = os.clock()
            while os.clock() - start < 0.14 do end
            note(tostring(coroutine.resume(waiting)))
        end)";
    let notes = notes(&(first.to_owned() + before));
    assert_eq!(notes, format!("false first: {TOO_LONG}"));
}

#[test]
fn a_module_that_a_request_loads_is_part_of_it() {
    let source = "
        request('late', function() require('./delays') never() end)
        task.wait(0.4)";
    assert_eq!(notes(source), format!("went on late: {TOO_LONG}"));
}

#[test]
fn a_request_that_nothing_wakes_is_stopped_at_the_end() {
    assert_eq!(
        notes("request('lost', function() coroutine.yield() end)"),
        format!("lost: {TOO_LONG}")
    );
}

#[test]
fn no_time_at_all_is_a_limit_too() {
    for time in [Duration::ZERO, Duration::from_nanos(1)] {
        let mut vm = vm();
        vm.limit(Limits {
            request: Some(time),
            ..Limits::default()
        });
        let (notes, result) = run_in(&mut vm, "while true do end");
        let error = format!("main.luau:1: a task was busy for longer than its limit of {time:?}");
        assert_eq!((&*notes, result), ("", Err(error)));
    }
}

#[test]
fn starting_requests_gives_background_work_no_more_time() {
    let source = "while true do request('short', function() end) end";
    let (notes, result) = run(&mut limited_vm(), source);
    let error = "main.luau:1: a task was busy for longer than its limit of 200ms";
    assert_eq!((&*notes, result), ("", Err(error.to_owned())));
}

/// The loop does not see that, because a script has resumed or closed it.
#[test]
fn nothing_waits_for_a_request_that_is_over() {
    for (end, expected) in [
        ("coroutine.resume(waiting)", "on"),
        ("coroutine.close(waiting)", ""),
        (
            "note(select(2, coroutine.resume(waiting, 'no pears')))",
            "on main.luau:1: no pears",
        ),
    ] {
        let mut vm = vm();
        vm.limit(Limits {
            request: Some(Duration::from_secs(60)),
            ..Limits::default()
        });
        let source = format!(
            "local waiting request('over', function() waiting = coroutine.running() local problem = coroutine.yield() note('on') if problem then error(problem) end end)
            {end}"
        );
        let start = Instant::now();
        let (notes, result) = run(&mut vm, &source);
        assert_eq!((&*notes, result), (expected, Ok(())), "{end}");
        assert!(start.elapsed() < Duration::from_secs(30), "{end}");
    }
}

/// While Luau collects, it closes the upvalues of a coroutine that nothing reaches before it frees that. Each request here is stopped in another step of a collection.
#[test]
fn coroutines_that_luau_is_about_to_free_are_left_to_it() {
    let source = "
        local kept = table.create(20000)
        for i = 1, 20000 do kept[i] = {} end
        for i = 1, 150 do
            request('late', function()
                for _ = 1, 50 do
                    local count = 0
                    coroutine.wrap(function() local own = {} coroutine.yield(function() own = count end) count += 1 end)()
                end
                never()
            end)
            for _ = 1, 500 do local _ = { i } end
            task.wait(0.001)
        end";
    assert_eq!(notes(source).matches(TOO_LONG).count(), 150);
}

/// Such as one that hands out turns to requests.
#[test]
fn a_late_request_leaves_the_worker_alone_that_has_resumed_it() {
    // It is there before the turn of the worker, or that has started it.
    for (before, start) in [("wait()", ""), ("", "wait()")] {
        let source = format!(
            "local waiting
            local function wait() request('late', function() waiting = coroutine.running() coroutine.yield() while true do end end) end
            {before}
            local worker = task.spawn(function()
                task.wait(0.06)
                {start}
                local began = os.clock()
                while os.clock() - began < 0.06 do end
                coroutine.resume(waiting)
                began = os.clock()
                while os.clock() - began < 0.06 do end
                note('worked')
                coroutine.yield()
                note('again')
            end)
            task.wait(0.6)
            coroutine.resume(worker)"
        );
        assert_eq!(
            notes(&source),
            format!("worked late: main.luau:2: {TOO_LONG} again"),
            "{before}{start}"
        );
    }
}

/// The time of what has resumed the request is up first.
#[test]
fn a_generator_outlives_the_request_that_its_turn_has_resumed() {
    let source = "
        local next_number = coroutine.wrap(function() local n = 0 while true do n += 1 coroutine.yield(n) end end)
        next_number()
        local began, waiting = os.clock(), nil
        while os.clock() - began < 0.12 do end
        request('late', function() waiting = coroutine.running() coroutine.yield() while true do next_number() end end)
        coroutine.resume(waiting)
        task.wait()
        note(if next_number() > 2 then 'works' else 'new')";
    assert_eq!(
        notes(source),
        format!("late: main.luau:6: {TOO_LONG} works")
    );
}

/// All that was known to end is late by then, also what the first one has called of others.
#[test]
fn a_request_that_starts_after_all_alarms_is_stopped() {
    let source = "
        local endless = coroutine.wrap(function() coroutine.yield() while true do end end)
        endless()
        request('first', function() endless() end)
        request('second', function() while true do end end)";
    assert_eq!(
        notes(source),
        format!("first: {TOO_LONG} second: main.luau:5: {TOO_LONG}")
    );
}

/// Otherwise this goes on for ever.
#[test]
fn requests_in_requests_give_background_work_no_more_time() {
    let source = "
        local function busy(time) local began = os.clock() while os.clock() - began < time do end end
        while true do
            request('outer', function() request('inner', function() busy(0.01) end) end)
            busy(0.005)
        end";
    let (notes, result) = run(&mut limited_vm(), source);
    let error = "main.luau:2: a task was busy for longer than its limit of 200ms";
    assert_eq!((&*notes, result), ("", Err(error.to_owned())));
}

/// However long the requests take that it resumes, only its own time counts.
#[test]
fn a_worker_outlives_requests_that_wait_again() {
    let source = "
        local function busy(time) local began = os.clock() while os.clock() - began < time do end end
        local waiting
        local worker = task.spawn(function()
            coroutine.yield()
            request('any', function() waiting = coroutine.running() while true do coroutine.yield() busy(0.12) end end)
            busy(0.06)
            coroutine.resume(waiting)
            busy(0.06)
            note('worked')
        end)
        coroutine.resume(worker)";
    assert_eq!(notes(source), format!("worked any: {TOO_LONG}"));
}

/// Another request is late before the loop hears of either.
#[test]
fn a_failure_that_a_script_has_seen_is_no_timeout() {
    let source = "
        local waiting
        request('failed', function()
            waiting = coroutine.running()
            coroutine.yield()
            task.delay(0.3, note, 'later')
            error('no pears')
        end)
        note(select(2, coroutine.resume(waiting)))
        request('late', function() while true do end end)";
    assert_eq!(
        notes(source),
        format!("main.luau:7: no pears late: main.luau:10: {TOO_LONG} later")
    );
}

/// `coroutine.resume` runs what a coroutine has left for its end in the one that has resumed it.
#[test]
fn nothing_cleans_up_for_a_stopped_request() {
    let source = "
        local waiting
        request('late', function()
            waiting = coroutine.running()
            coroutine.finally(waiting, function() note('on') end)
            coroutine.yield()
            while true do end
        end)
        note(tostring(coroutine.resume(waiting)))";
    assert_eq!(
        notes(source),
        format!("false late: main.luau:7: {TOO_LONG}")
    );
}

#[test]
fn a_request_that_is_over_does_not_hide_the_error_of_the_script() {
    for end in ["resume", "close"] {
        let source = format!(
            "local waiting
            request('over', function() waiting = coroutine.running() coroutine.yield() end)
            coroutine.{end}(waiting)
            error('no pears')"
        );
        let (notes, result) = run(&mut limited_vm(), &source);
        let error = "main.luau:4: no pears".to_owned();
        assert_eq!((&*notes, result), ("", Err(error)), "{end}");
    }
}

/// Also not until its next call, by whoever gets control right after it was stopped.
#[test]
fn nothing_runs_for_a_request_once_it_was_stopped() {
    for wake in ["coroutine.resume(other)", "coroutine.close(other)"] {
        let source = format!(
            "local other
            local state = 'untouched'
            request('late', function()
                other = coroutine.create(function() coroutine.yield() state = 'resumed' end)
                coroutine.finally(other, function() state = 'cleaned up' end)
                coroutine.resume(other)
                while true do end
            end)
            {wake}
            note(state)"
        );
        assert_eq!(
            notes(&source),
            format!("untouched late: main.luau:7: {TOO_LONG}"),
            "{wake}"
        );
    }
}

/// What it has waited for still comes, and is dropped.
#[test]
fn a_request_that_was_closed_while_it_waited_is_over() {
    for wait in ["task.wait(0.02)", "echo(20, '')"] {
        let source = format!(
            "local waiting
            request('closed', function()
                waiting = coroutine.running()
                task.delay(0.3, note, 'later')
                {wait}
            end)
            coroutine.close(waiting)"
        );
        assert_eq!(notes(&source), "later", "{wait}");
    }
}

#[test]
fn requests_that_are_late_together_are_told_in_order() {
    let source = "
        for i = 1, 50 do request(i, function() task.delay(60, note, 'on') task.wait(60) end) end
        task.delay(0.3, note, 'others')";
    let mut expected: Vec<_> = (1..=50).map(|i| format!("{i}: {TOO_LONG}")).collect();
    expected.push("others".to_owned());
    assert_eq!(notes(source), expected.join(" "));
}

/// Its time is up while another one is busy, and no coroutine of its own runs then.
#[test]
fn nothing_runs_for_a_request_that_is_late_while_it_waits() {
    for wake in ["coroutine.resume(waiting)", "coroutine.close(waiting)"] {
        let source = format!(
            "local waiting
            local state = 'untouched'
            request('first', function()
                waiting = coroutine.running()
                coroutine.finally(waiting, function() state = 'cleaned up' end)
                coroutine.yield()
                state = 'resumed'
            end)
            task.wait(0.1)
            request('second', function()
                local began = os.clock()
                while os.clock() - began < 0.14 do end
                {wake}
                note(state)
            end)"
        );
        assert_eq!(
            notes(&source),
            format!("untouched first: {TOO_LONG}"),
            "{wake}"
        );
    }
}

/// Neither its time nor its end concern what it has left.
#[test]
fn what_a_closed_request_has_left_is_background_work() {
    let source = "
        local waiting
        request('closed', function()
            waiting = coroutine.running()
            task.spawn(function() task.wait(0.05) while true do end end)
            task.delay(0.3, function() error('no pears') end)
            coroutine.yield()
        end)
        coroutine.close(waiting)
        task.delay(0.5, note, 'others')";
    let start = Instant::now();
    let notes = notes(source);
    assert_eq!(
        notes,
        "!main.luau:5: a task was busy for longer than its limit of 200ms !main.luau:6: no pears others"
    );
    assert!(start.elapsed() < Duration::from_secs(20));
}

/// The loop waits for both at once then.
#[test]
fn a_wait_that_ends_with_the_time_of_its_request_comes_too_late() {
    let source = "
        local state = 'untouched'
        request('late', function() task.wait(0.2) state = 'resumed' end)
        task.wait(0.3)
        note(state)";
    assert_eq!(notes(source), format!("late: {TOO_LONG} untouched"));
}

#[test]
fn closing_a_late_request_tells_that_it_has_failed() {
    let source = "
        local waiting, with_values
        request('first', function() waiting = coroutine.running() coroutine.yield() end)
        request('second', function() with_values = coroutine.running() coroutine.yield('pears', 'plums') end)
        task.wait(0.1)
        request('third', function()
            local began = os.clock()
            while os.clock() - began < 0.14 do end
            for _, late in { waiting, with_values } do
                local ok, problem = coroutine.close(late)
                note(tostring(ok) .. ' ' .. tostring(problem))
            end
        end)";
    assert_eq!(
        notes(source),
        format!("false nil false nil first: {TOO_LONG} second: {TOO_LONG}")
    );
}

#[test]
fn a_host_can_stop_a_script_with_requests() {
    for slow in [
        "while true do end",
        "while true do pcall(error) end",
        "task.wait(60)",
        "never()",
        "coroutine.yield()",
    ] {
        let mut vm = vm();
        // So long that only the host can stop anything.
        vm.limit(Limits {
            request: Some(Duration::from_secs(3600)),
            ..Limits::default()
        });
        let handle = vm.stop_handle();
        let stopper = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            handle.stop();
        });
        let source = format!("request('slow', function() {slow} end)");
        let (notes, result) = run(&mut vm, &source);
        stopper.join().unwrap();
        let error = result.unwrap_err();
        assert!(
            error.ends_with("the host has stopped the script"),
            "{slow}: {error}"
        );
        assert_eq!(notes, "", "{slow}");
    }
}

#[test]
fn requests_have_their_limit_beside_a_stop_handle() {
    let mut vm = limited_vm();
    let _handle = vm.stop_handle();
    let source = "request('slow', function() while true do end end) task.wait(0.1) request('quick', function() note('quick') end)";
    let (notes, result) = run(&mut vm, source);
    assert_eq!(result, Ok(()));
    assert_eq!(notes, format!("slow: main.luau:1: {TOO_LONG} quick"));
}
