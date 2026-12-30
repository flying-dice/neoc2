//! The arguments of the script, which a library has from neoc.

use std::sync::OnceLock;

use neoc_module::{Libraries, Module, NeocFunction};

use super::shop::{Load, run_in, vm_with, vm_with_sources};
use crate::{NativeOffer, Vm};

fn library() -> Load {
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    let libraries = LIBRARIES.get_or_init(|| {
        let module = Module::new().from_neoc(NeocFunction::ScriptArguments);
        module.into_libraries()
    });
    Load::V2(libraries.v2)
}

fn run_with(vm: &mut Vm, arguments: &[&[u8]], script: &str) {
    let script = format!("local native = require('./native') {script}");
    vm.run_with_arguments(c"@main.luau", script.as_bytes(), arguments)
        .unwrap();
}

#[test]
fn each_call_gets_a_new_list_of_the_bytes_that_the_host_gave() {
    let mut vm = vm_with(vec![("native", library())]);
    run_with(
        &mut vm,
        &[b"main.luau", b"\xff\x00pears", b"", b"plums"],
        r"local first = native.script_arguments()
        assert(#first == 4 and first[1] == 'main.luau' and first[2] == '\xff\0pears')
        assert(first[3] == '' and first[4] == 'plums')
        first[1] = 'changed'
        table.insert(first, 'more')
        local second = native.script_arguments()
        assert(second ~= first and #second == 4 and second[1] == 'main.luau')",
    );
    // Nothing is left of them for a run without any.
    run_in(&mut vm, "assert(#native.script_arguments() == 0)").unwrap();
}

/// Also has them while it loads.
const CHILD: &str = "
local native = require('./native')
local at_load = native.script_arguments()
return {
    look = function() return at_load, native.script_arguments() end,
    look_in_another = function() return require('@lute/vm').create('./child').look() end,
}";

fn vm_with_children() -> Vm {
    let mut vm = vm_with_sources(vec![("native", library())], &[("child", CHILD)]);
    vm.offer_to_native_modules(NativeOffer::ALL);
    vm.add_child_vms(|| Ok(vm_with_children()));
    vm
}

#[test]
fn the_vms_that_a_script_creates_get_them_too() {
    run_with(
        &mut vm_with_children(),
        &[b"main.luau", b"\xffpears"],
        r"local child = require('@lute/vm').create('./child')
        for _, look in { child.look, child.look_in_another } do
            for _, found in { look() } do
                assert(#found == 2 and found[1] == 'main.luau' and found[2] == '\xffpears')
            end
            assert(select('#', look()) == 2)
        end",
    );
}

#[test]
fn a_host_that_only_offers_tasks_refuses_them() {
    let mut vm = vm_with(vec![("native", library())]);
    vm.offer_to_native_modules(NativeOffer::TASKS);
    let error = run_in(&mut vm, "").unwrap_err();
    let expected = "'script_arguments' is not offered by this program";
    assert!(error.contains(expected), "{error}");
}
