//! What a library has from neoc does what the function of Lute does that it stands for. Each script runs with both.

use std::sync::OnceLock;

use neoc_module::{Libraries, Module, NeocFunction};

use super::shop::{Load, NOTES, Shape, run_in, vm_without_offers};
use crate::{NativeOffer, Vm};

/// Nothing else, so that these need no other offer.
const OFFERS: &[NativeOffer] = &[
    NativeOffer::RESUME,
    NativeOffer::DEFER_SELF,
    NativeOffer::PARSE,
    NativeOffer::PARSE_EXPR,
    NativeOffer::CREATE_SPAN,
];

fn libraries() -> Libraries {
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    *LIBRARIES.get_or_init(|| {
        let module = Module::new()
            .from_neoc(NeocFunction::Resume)
            .from_neoc(NeocFunction::DeferSelf)
            .from_neoc(NeocFunction::Parse)
            .from_neoc(NeocFunction::ParseExpr)
            .from_neoc(NeocFunction::CreateSpan);
        module.into_libraries()
    })
}

fn vm(library: Load) -> Vm {
    let mut vm = vm_without_offers(vec![("native", library)]);
    vm.offer_to_native_modules(OFFERS);
    vm
}

const OF_LUTE: &str = "local task, luau = require('@lute/task'), require('@neoc/luau')
    local resume, defer_self = task.resume, task.deferSelf
    local parse, parse_expr, create_span = luau.parse, luau.parseExpr, luau.create";

const OF_NATIVE: &str = "local task = require('@lute/task')
    local resume, defer_self = native.resume, native.defer_self
    local parse, parse_expr, create_span = native.parse, native.parse_expr, native.create_span";

/// Runs the script with the functions of Lute, and with those of a library by each interface.
#[track_caller]
fn assert_notes(script: &str, expected: &[&str]) {
    let Libraries { v1, v2 } = libraries();
    for (functions, library) in [
        (OF_LUTE, Load::V2(v2)),
        (OF_NATIVE, Load::V1(v1)),
        (OF_NATIVE, Load::V2(v2)),
    ] {
        let script = format!(
            "{functions}
            local function why(...)
                note((string.gsub(select(2, pcall(...)), '^main.luau:%d+: ', '')))
            end
            {script}"
        );
        run_in(&mut vm(library), &script).unwrap();
        assert_eq!(NOTES.take(), expected, "{functions}");
    }
}

#[test]
fn each_is_refused_unless_the_host_offers_it() {
    for offer in OFFERS {
        let name = offer.function.name();
        let others = OFFERS.iter().filter(|it| it.function != offer.function);
        let others: &'static [_] = Vec::leak(others.copied().collect());
        for library in [Shape::of_neoc(name).v1(), Shape::of_neoc(name).v2(0)] {
            for offers in [&[], NativeOffer::TASKS, others] {
                let mut vm = vm_without_offers(vec![("native", library)]);
                vm.offer_to_native_modules(offers);
                let error = run_in(&mut vm, "note('used')").unwrap_err();
                let expected = format!("'{name}' is not offered by this program");
                assert!(error.contains(&expected), "{error}");
                assert!(NOTES.take().is_empty());
            }
            let script = format!("assert(type(native.{name}) == 'function')");
            run_in(&mut vm(library), &script).unwrap();
        }
    }
}

#[test]
fn resume_runs_a_coroutine_at_once_and_returns_it() {
    assert_notes(
        "local routine = coroutine.create(function(...)
            note(table.concat({ ... }, '-'))
            note(coroutine.yield())
        end)
        assert(resume(routine, 'a', 'b') == routine)
        note('meanwhile')
        resume(routine, 'again')
        note(coroutine.status(routine))",
        &["a-b", "meanwhile", "again", "dead"],
    );
}

#[test]
fn resume_refuses_what_it_cannot_resume() {
    assert_notes(
        "local dead = coroutine.create(function() end)
        resume(dead)
        why(resume, dead)
        why(resume, coroutine.running())
        why(resume, print)
        why(resume)",
        &[
            "cannot resume thread with status dead",
            "cannot resume thread with status running",
            "Expected a thread as the first argument.",
            "Expected a thread as the first argument.",
        ],
    );
}

#[test]
fn an_error_in_a_resumed_coroutine_is_not_one_of_the_caller() {
    assert_notes(
        "local fails = coroutine.create(function() error('own') end)
        note(tostring(resume(fails) == fails))
        note(coroutine.status(fails))",
        &["true", "dead"],
    );
}

#[test]
fn defer_self_lets_those_run_that_have_a_turn() {
    assert_notes(
        "task.defer(function() note('a1') defer_self() note('a2') end)
        task.defer(function() note('b1') defer_self() note('b2') end)
        note(tostring(select('#', defer_self())))
        note('main')",
        &["a1", "b1", "0", "main", "a2", "b2"],
    );
}

/// The turn stays, so the coroutine gets it at the next place where it waits.
#[test]
fn something_else_can_resume_a_coroutine_in_defer_self() {
    assert_notes(
        "local waits = coroutine.create(function()
            note(defer_self())
            note(tostring((coroutine.yield())))
        end)
        resume(waits)
        resume(waits, 'early')
        note('main')",
        &["early", "main", "nil"],
    );
}

#[test]
fn defer_self_refuses_arguments_and_places_that_cannot_wait() {
    // The turn for the second one is there already, as in Lute. So the script must still be running to take it.
    assert_notes(
        "why(defer_self, 1)
        why(table.sort, { 2, 1 }, function() defer_self() end)
        coroutine.yield()
        note('on')",
        &[
            "task.deferSelf does not take any arguments",
            "attempt to yield across metamethod/C-call boundary",
            "on",
        ],
    );
}

/// Writes a tree as text, with its fields in order. A local also has its address as a key, which differs each time.
const SHOW: &str = "local function show(value)
        if type(value) ~= 'table' then return tostring(value) end
        assert(table.isfrozen(value))
        local fields = {}
        for key, inside in value do
            if type(key) ~= 'userdata' then table.insert(fields, `{key}={show(inside)}`) end
        end
        table.sort(fields)
        return `\\{{table.concat(fields, ' ')}\\}`
    end";

#[test]
fn trees_are_those_of_lute() {
    let script = format!(
        "{SHOW}
        local luau = require('@neoc/luau')
        for _, source in {{ '', '-- pears\\nreturn f(1, \"x\") :: number', 'local a = 3\\nif a then a += 1 end' }} do
            assert(show(parse(source)) == show(luau.parse(source)))
        end
        for _, source in {{ '1 + 2', '{{ a = f, [1] = `b{{c}}` }}' }} do
            assert(show(parse_expr(source)) == show(luau.parseExpr(source)))
        end
        note(parse('return 1').root.statements[1].tag)
        note(parse_expr('1 + 2').tag)"
    );
    assert_notes(&script, &["return", "binary"]);
}

#[test]
fn mistakes_in_a_source_are_errors() {
    assert_notes(
        "local luau = require('@neoc/luau')
        for _, source in { 'local =', 'return (', '1 +' } do
            local is_ok, problem = pcall(parse, source)
            assert(not is_ok and problem == select(2, pcall(luau.parse, source)), problem)
        end
        for _, source in { '', '1 +', 'local a = 1' } do
            local is_ok, problem = pcall(parse_expr, source)
            assert(not is_ok and problem == select(2, pcall(luau.parseExpr, source)), problem)
        end
        assert(not pcall(parse))
        assert(not pcall(parse_expr, {}))
        note('all')",
        &["all"],
    );
}

#[test]
fn spans_are_those_of_the_trees() {
    assert_notes(
        "local span = create_span({ beginLine = 1, beginColumn = 2.5, endLine = 3, endColumn = 4, more = 5 })
        note(table.concat({ span.beginLine, span.beginColumn, span.endLine, span.endColumn }, ' '))
        assert(table.isfrozen(span) and span.more == nil)
        local location = parse_expr('1 + 2').location
        assert(getmetatable(span) == getmetatable(location))
        assert(location < span and not (span < location))
        why(create_span)
        assert(not pcall(create_span, {}))
        assert(not pcall(create_span, 5))",
        &["1 2 3 4", "span.create: expected 1 argument, but got 0"],
    );
}
