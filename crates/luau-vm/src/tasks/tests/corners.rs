//! What happens rarely: full stacks, no memory, odd names, and coroutines that get turns where nobody expects them.

use std::panic::{AssertUnwindSafe, catch_unwind};

use luau_sys::*;

use super::*;

/// The values of turns are taken from the stack of the coroutine in the same order, whatever it waits for.
#[test]
fn a_coroutine_in_an_async_call_gets_turns_as_one_that_waits_for_a_time() {
    let turns = |wait: &str| {
        let source = format!(
            "local start = os.clock()
            local waits = task.spawn(function()
                note(table.concat({{ {wait} }}, '-'))
                note(table.concat({{ coroutine.yield() }}, '-'))
                if os.clock() - start >= 0.3 then note('late') end
                note(type((coroutine.yield())))
            end)
            task.defer(waits, 'a')
            task.defer(waits, 'b', 'c')
            task.defer(let_go)"
        );
        notes(&source)
    };
    // The machine can be so busy that the time is over before the turns.
    let time = (0..20)
        .map(|_| turns("task.wait(0.3)"))
        .find(|noted| !noted.contains("late"));
    let time = time.unwrap();
    let before_result = time.strip_suffix("number").unwrap();
    let call = turns("wait_until_let_go()").replace("late ", "");
    assert_eq!(call, format!("{before_result}string"));
}

/// Luau expects its own values at fixed places then. What the coroutine gets here is gone once `coroutine.resume` returns, as in Lute.
#[test]
fn a_coroutine_can_get_a_turn_from_one_that_it_has_resumed_and_that_cleans_up() {
    for values in ["", ", 'x'", ", 1, 5", ", {}, 1, 2, 3"] {
        let source = format!(
            "local outer = coroutine.running()
            local inner = coroutine.create(function()
                coroutine.finally(coroutine.running(), function(how) note(how) end)
                task.defer(outer{values})
                return 'result'
            end)
            note(select(2, coroutine.resume(inner)))"
        );
        assert_eq!(notes(&source), "finished result", "{values}");
    }
}

#[test]
fn an_async_function_can_get_as_many_arguments_as_a_script_can_give() {
    for count in [7990, 7997] {
        let source = format!("note(echo(0, 'called', table.unpack(table.create({count}, 1))))");
        assert_eq!(notes(&source), "called", "{count}");
    }
}

/// On Unix, a file can have any bytes in its name.
#[test]
fn an_error_of_an_async_call_has_the_name_of_the_script_as_it_is() {
    let source = b"
        local _, problem = pcall(function() fail('rain') end)
        note(if string.find(tostring(problem), '\\xff.luau:2: rain', 1, true) then 'same' else 'other')";
    let mut vm = vm();
    NOTES.take();
    vm.run(c"@\xff.luau", source).unwrap();
    assert_eq!(NOTES.take(), ["same"]);
}

#[test]
fn an_error_with_wrong_bytes_is_told_with_others_in_their_place() {
    let (_, error) = failure("error('a\\xffb\\xf0\\x9f', 0)");
    assert_eq!(error, "a\u{fffd}b\u{fffd}");
}

#[test]
fn a_run_that_does_not_start_says_nothing_of_the_one_before() {
    struct Runs(Vm);
    impl Drop for Runs {
        fn drop(&mut self) {
            assert!(self.0.run(c"=test", b"").is_err());
            NOTES.set(vec![self.0.is_last_error_ignored().to_string()]);
        }
    }
    let mut runs = Runs(vm());
    let failed = run_in(&mut runs.0, "task.wait() error('no')").1;
    failed.unwrap_err();
    assert!(runs.0.is_last_error_ignored());
    let result = catch_unwind(AssertUnwindSafe(move || {
        let _runs = runs;
        panic!("on purpose");
    }));
    assert!(result.is_err());
    assert_eq!(NOTES.take(), ["false"]);
}

/// Lute crashes. Here it gets one value more than a script can give it.
#[test]
fn what_a_coroutine_has_waited_for_fits_on_a_full_stack() {
    let mut vm = vm();
    vm.register(c"fill", |state| {
        // SAFETY: the call is running, and the test gives it a coroutine that waits.
        unsafe {
            state.return_pushed(|l| {
                let coroutine = lua_tothread(l, 1);
                while lua_checkstack(coroutine, 1) != 0 {
                    lua_pushnil(coroutine);
                }
                0
            })
        }
    })
    .unwrap();
    let source = "
        fill(task.spawn(function() note(type(task.wait(0.01))) end))
        fill(task.spawn(function() note(echo(20, 'called')) end))";
    let (noted, result) = run_in(&mut vm, source);
    result.unwrap();
    for text in ["number", "called"] {
        assert!(noted.contains(text), "{noted}");
    }
}

/// Such as one of `coroutine.wrap`, which leaves the results of the other on its stack without a look at how much room there is. Valgrind sees what is written behind it.
#[test]
fn a_turn_leaves_room_for_the_function_that_its_coroutine_is_in() {
    let source = "
        local many = table.create(19, 1)
        -- The arguments make its stack larger first, so that the values can fill it.
        local arguments = table.create(45, 1)
        for count = 0, 60 do
            local values = table.create(count, 1)
            coroutine.wrap(function(...)
                local resumes = coroutine.running()
                local inner = coroutine.wrap(function()
                    task.defer(resumes, table.unpack(values))
                    return table.unpack(many)
                end)
                assert(select('#', inner()) == 19)
            end)(table.unpack(arguments))
        end
        note('done')";
    assert!(failure(source).0.starts_with("done"));
}

/// It could not even take the 20 more that every function in C may need.
#[test]
fn a_coroutine_that_has_resumed_another_can_get_as_many_values_as_in_lute() {
    let source = "
        local outer = coroutine.running()
        note(select(2, coroutine.resume(coroutine.create(function()
            return if task.defer(outer, table.unpack(table.create(7980, 1))) == outer then 'given' else 'other'
        end))))";
    assert_eq!(notes(source), "given");
}

#[test]
fn a_coroutine_that_runs_another_task_can_get_as_many_values_as_in_lute() {
    let source = "
        local outer = coroutine.running()
        task.spawn(function()
            local turned = task.defer(outer, table.unpack(table.create(7980, 1)))
            note(if turned == outer then 'given' else 'other')
        end)";
    assert_eq!(notes(source), "given");
}

/// As in Lute, what the outer one has passed to `task.spawn` counts for how many values it can get meanwhile.
#[test]
fn a_coroutine_that_runs_another_task_keeps_its_arguments() {
    let source = "
        local outer = coroutine.running()
        local many = table.create(3950, 1)
        task.spawn(function()
            for _ = 1, 2 do note(tostring(pcall(task.defer, outer, table.unpack(many)))) end
        end, table.unpack(table.create(100, 1)))";
    assert_eq!(notes(source), "true false");
}

/// Its arguments are on its stack already, so they need no more room. `defer` puts them there again, as in Lute.
#[test]
fn the_running_coroutine_can_be_delayed_with_many_values() {
    let source = "
        local runs = coroutine.running()
        local many = table.create(5000, 1)
        note(if task.delay(0, runs, table.unpack(many)) == runs then 'delayed' else 'other')
        note(tostring(pcall(task.defer, runs, table.unpack(many))))";
    assert_eq!(notes(source), "delayed false");
}

/// The texts that tell that it cannot be resumed pile up on its stack.
#[test]
fn a_failed_coroutine_can_get_turns_until_there_is_no_memory() {
    for allocations in 0..20 {
        let mut vm = vm();
        vm.offer(c"refuse_after", |allocations: u32| {
            ALLOCATIONS_LEFT.set(Some(allocations));
        })
        .unwrap();
        let source = format!(
            "local failed = coroutine.create(error)
            coroutine.resume(failed, 'no')
            for _ = 1, 100 do task.defer(failed) end
            refuse_after({allocations})"
        );
        let _ = run_in(&mut vm, &source);
        ALLOCATIONS_LEFT.set(None);
        assert_eq!(run_in(&mut vm, "note('on')").0, "on");
    }
}
