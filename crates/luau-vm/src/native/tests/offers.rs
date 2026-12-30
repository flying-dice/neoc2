//! What a host offers to native modules, as [`NativeOffer`] says.

use std::sync::OnceLock;

use neoc_module::{Libraries, Module, NeocFunction, interface::kind};

use super::shop::{Load, NOTES, Shape, run_in, vm_without_offers};
use crate::{NativeOffer, Vm};

fn vm_offering(library: Load, offers: &'static [NativeOffer]) -> Vm {
    let mut vm = vm_without_offers(vec![("native", library)]);
    vm.offer_to_native_modules(offers);
    vm
}

/// Only with what is in `TASKS`.
fn of_tasks() -> Libraries {
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    *LIBRARIES.get_or_init(|| {
        let neoc = Module::new()
            .from_neoc(NeocFunction::Spawn)
            .from_neoc(NeocFunction::Defer)
            .from_neoc(NeocFunction::Delay)
            .from_neoc(NeocFunction::Wait);
        Module::new().module("neoc", neoc).into_libraries()
    })
}

/// With the type checker inside a module inside another, after a function that `TASKS` has.
fn nested() -> Libraries {
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    *LIBRARIES.get_or_init(|| {
        let inner = Module::new().from_neoc(NeocFunction::TypeOfModule);
        let outer = Module::new()
            .from_neoc(NeocFunction::Wait)
            .module("inner", inner);
        Module::new().module("neoc", outer).into_libraries()
    })
}

#[test]
fn all_offers_each_function_of_neoc_once() {
    assert_eq!(NativeOffer::ALL.len(), NeocFunction::ALL.len());
    for function in NeocFunction::ALL {
        let offers = NativeOffer::ALL.iter();
        let count = offers.filter(|offer| offer.function == *function).count();
        assert_eq!(count, 1, "{function:?}");
    }
}

/// A host that names `TASKS` must not offer more after an update.
#[test]
fn tasks_stay_the_same_four() {
    let functions: Vec<_> = NativeOffer::TASKS.iter().map(|it| it.function).collect();
    let expected = [
        NeocFunction::Spawn,
        NeocFunction::Defer,
        NeocFunction::Delay,
        NeocFunction::Wait,
    ];
    assert_eq!(functions, expected);
}

#[test]
fn a_library_that_wants_only_what_is_offered_works() {
    for library in [Load::V1(of_tasks().v1), Load::V2(of_tasks().v2)] {
        let mut vm = vm_offering(library, NativeOffer::TASKS);
        let script = "local neoc = native.neoc
            neoc.spawn(function() neoc.wait(0.01) note('spawned') end)
            neoc.defer(note, 'deferred')
            neoc.delay(0.02, note, 'delayed')";
        run_in(&mut vm, script).unwrap();
        assert_eq!(NOTES.take(), ["deferred", "spawned", "delayed"]);
    }
}

#[test]
fn a_library_that_wants_what_is_not_offered_does_not_load() {
    let top = Shape::of_neoc("type_of_module");
    let libraries = [
        top.v1(),
        top.v2(0),
        Load::V1(nested().v1),
        Load::V2(nested().v2),
    ];
    for library in libraries {
        let mut vm = vm_offering(library, NativeOffer::TASKS);
        let error = run_in(&mut vm, "note('used')").unwrap_err();
        let expected = "'type_of_module' is not offered by this program";
        assert!(
            error.contains("could not load the native module") && error.contains(expected),
            "{error}"
        );
        assert!(NOTES.take().is_empty());
        // Nor can a script that catches the error get anything of it.
        let script = "local is_ok, problem = pcall(require, './native')
            assert(not is_ok)
            note(problem)";
        vm.run(c"@main.luau", script.as_bytes()).unwrap();
        let notes = NOTES.take();
        assert!(notes[0].contains(expected), "{notes:?}");
    }
}

#[test]
fn a_vm_offers_nothing_by_default() {
    for library in [Load::V1(of_tasks().v1), Load::V2(of_tasks().v2)] {
        let mut vm = vm_without_offers(vec![("native", library)]);
        let error = run_in(&mut vm, "").unwrap_err();
        assert!(
            error.contains("'spawn' is not offered by this program"),
            "{error}"
        );
    }
}

#[test]
fn a_library_without_functions_of_neoc_needs_no_offers() {
    let ordinary = Shape {
        name: "pick",
        parameters: &[],
        result: kind::NOTHING,
        flags: 0,
    };
    for library in [ordinary.v1(), ordinary.v2(0)] {
        let mut vm = vm_without_offers(vec![("native", library)]);
        run_in(&mut vm, "assert(type(native.pick) == 'function')").unwrap();
    }
}
