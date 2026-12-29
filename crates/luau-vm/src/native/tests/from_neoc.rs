//! Functions that a library has from neoc, with [`flag::FROM_NEOC`].

use std::{
    sync::{Barrier, OnceLock},
    thread,
    time::Duration,
};

use neoc_module::{
    Libraries, Module, NeocFunction,
    interface::{flag, kind},
};

use super::shop::{Load, NOTES, Shape, run_in, vm_with};
use crate::{
    Vm,
    tests::{memory_limit, time_limit},
};

/// With every function of neoc in `native.neoc`.
fn libraries() -> Libraries {
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    *LIBRARIES.get_or_init(|| {
        let neoc = NeocFunction::ALL
            .iter()
            .fold(Module::new(), |module, function| {
                module.from_neoc(*function)
            });
        Module::new().module("neoc", neoc).into_libraries()
    })
}

fn vm() -> Vm {
    vm_with(vec![("native", Load::V2(libraries().v2))])
}

fn error_of(library: Load) -> String {
    run_in(&mut vm_with(vec![("native", library)]), "").unwrap_err()
}

#[test]
fn both_interfaces_give_every_function_of_neoc() {
    let names: Vec<_> = NeocFunction::ALL.iter().map(|it| it.name()).collect();
    let script = format!(
        "for _, name in {{ '{}' }} do assert(type(native.neoc[name]) == 'function', name) end
        assert(table.isfrozen(native.neoc))",
        names.join("', '")
    );
    for library in [Load::V1(libraries().v1), Load::V2(libraries().v2)] {
        run_in(&mut vm_with(vec![("native", library)]), &script).unwrap();
    }
    for name in names {
        let script = "assert(select('#', native) == 1)";
        for library in [Shape::of_neoc(name).v1(), Shape::of_neoc(name).v2(0)] {
            run_in(&mut vm_with(vec![("native", library)]), script).unwrap();
        }
    }
}

#[test]
fn a_name_of_neoc_that_this_program_does_not_know_is_refused() {
    for library in [Shape::of_neoc("f").v1(), Shape::of_neoc("f").v2(0)] {
        let error = error_of(library);
        assert!(
            error.contains("'f' needs a newer version of neoc"),
            "{error}"
        );
    }
}

#[test]
fn a_function_of_neoc_that_has_more_than_its_name_is_refused() {
    let right = Shape::of_neoc("wait");
    let wrong = [
        Shape {
            parameters: &[kind::F64],
            ..right
        },
        Shape {
            result: kind::F64,
            ..right
        },
        Shape {
            flags: flag::FROM_NEOC | flag::ON_THREAD,
            ..right
        },
        Shape {
            flags: flag::FROM_NEOC | 32,
            ..right
        },
    ];
    let libraries = wrong.iter().flat_map(|shape| [shape.v1(), shape.v2(0)]);
    // Only the second interface can name the type of an object, or have methods.
    for library in libraries.chain([right.v2(1), right.method()]) {
        let error = error_of(library);
        assert!(
            error.contains("'wait' needs a newer version of neoc"),
            "{error}"
        );
    }
}

#[test]
fn each_vm_runs_its_own_tasks() {
    static BOTH: Barrier = Barrier::new(2);
    let script = |own: &'static str| {
        thread::spawn(move || {
            let mut vm = vm();
            vm.offer(c"meet", || {
                BOTH.wait();
            })
            .unwrap();
            let script = format!(
                "local neoc = native.neoc
                assert(mine == nil)
                mine = '{own}'
                neoc.spawn(function()
                    meet()
                    neoc.wait(0.01)
                    note(mine)
                end)
                neoc.defer(function()
                    meet()
                    note(mine)
                end)"
            );
            run_in(&mut vm, &script).unwrap();
            assert_eq!(NOTES.take(), [own, own]);
        })
    };
    for thread in ["pears", "plums"].map(script) {
        thread.join().unwrap();
    }
}

#[test]
fn a_time_limit_stops_a_script_in_wait_and_its_tasks_never_go_on() {
    let mut vm = vm();
    vm.limit(time_limit(Duration::from_millis(200)));
    let script = "local neoc = native.neoc
        neoc.spawn(function() neoc.wait(1000) note('task') end)
        neoc.defer(function() neoc.wait(1000) note('deferred') end)
        note('waits')
        neoc.wait(1000)
        note('main')";
    let error = run_in(&mut vm, script).unwrap_err();
    assert!(error.contains("longer than its limit of 200ms"), "{error}");
    assert_eq!(NOTES.take(), ["waits"]);
    // The turns that waited are gone, and the VM goes on.
    run_in(&mut vm, "native.neoc.wait(0.01) note('next')").unwrap();
    assert_eq!(NOTES.take(), ["next"]);
    run_in(&mut vm, script).unwrap_err();
    drop(vm);
    assert_eq!(NOTES.take(), ["waits"]);
}

#[test]
fn a_request_limit_stops_a_request_in_wait() {
    let mut vm = vm();
    vm.limit(crate::Limits {
        time: Some(Duration::from_secs(60)),
        request: Some(Duration::from_millis(100)),
        ..crate::Limits::default()
    });
    run_in(
        &mut vm,
        "local requests = require('@neoc/requests')
        local is_stopped = false
        requests.spawn(function()
            native.neoc.wait(1000)
            note('after the wait')
        end, function()
            is_stopped = true
            note('stopped')
        end)
        while not is_stopped do native.neoc.wait(0.01) end",
    )
    .unwrap();
    assert_eq!(NOTES.take(), ["stopped"]);
}

#[test]
fn a_vm_with_limits_refuses_to_create_one_as_lute_does() {
    let mut vm = vm();
    vm.limit(memory_limit(64 << 20));
    run_in(
        &mut vm,
        "local lute = require('@lute/vm')
        local function problem_of(create)
            local _, problem = pcall(function() create('./other') end)
            return problem
        end
        local expected, problem = problem_of(lute.create), problem_of(native.neoc.create_vm)
        assert(problem == expected, problem)
        assert(string.find(problem, 'a script with limits cannot create a VM'), problem)",
    )
    .unwrap();
}
