//! What happens rarely: full stacks, no memory, odd names, and coroutines that get turns where nobody expects them.

use std::panic::catch_unwind;

use super::*;

/// Each turn brings its own values, in the same order whatever the coroutine waits for.
#[test]
fn a_coroutine_in_an_async_call_gets_turns_as_one_that_waits_for_a_time() {
    thread_local! {
        static MAY_END: Cell<bool> = const { Cell::new(false) };
    }
    async fn hold() -> String {
        while !MAY_END.get() {
            tokio::task::yield_now().await;
        }
        "result".to_owned()
    }
    let turns = |wait: &str| {
        MAY_END.set(false);
        let mut vm = vm();
        vm.offer_async(c"hold", hold).unwrap();
        vm.offer(c"let_go", || MAY_END.set(true)).unwrap();
        let source = format!(
            "local start = os.clock()
            local waits = task.spawn(function()
                note(table.concat({{ {wait} }}, '-'))
                note(table.concat({{ coroutine.yield() }}, '-'))
                note(if os.clock() - start < 0.3 then 'in time' else 'late')
                note(type((coroutine.yield())))
            end)
            task.defer(waits, 'a')
            task.defer(waits, 'b', 'c')
            task.defer(let_go)"
        );
        let (noted, result) = run_in(&mut vm, &source);
        result.unwrap();
        noted
    };
    // The machine can be so busy that the time is over before the turns.
    let time = (0..20)
        .map(|_| turns("task.wait(0.3)"))
        .find(|noted| !noted.contains("late"));
    let time = time.unwrap();
    let before_result = time.strip_suffix("number").unwrap();
    assert_eq!(turns("hold()"), format!("{before_result}string"));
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
    let result = catch_unwind(|| {
        let mut runs = Runs(vm());
        run_in(&mut runs.0, "task.wait() error('no')")
            .1
            .unwrap_err();
        assert!(runs.0.is_last_error_ignored());
        panic!("on purpose");
    });
    assert!(result.is_err());
    assert_eq!(NOTES.take(), ["false"]);
}

/// Lute crashes. Here it gets one value more than a script can give it.
#[test]
fn what_a_coroutine_has_waited_for_fits_on_a_full_stack() {
    let source = "
        local function fill(waits)
            while pcall(task.delay, 0.5, waits, table.unpack(table.create(100, 'filled'))) do end
            while pcall(task.delay, 0.5, waits, 'filled') do end
        end
        fill(task.spawn(function() note(type(task.wait(0.02))) end))
        fill(task.spawn(function() note(echo(40, 'called')) end))
        task.delay(0.06, note, 'other')";
    let (noted, _) = failure(source);
    for text in ["number", "called", "other"] {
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
