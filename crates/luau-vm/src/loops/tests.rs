use std::{
    cell::Cell,
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    slice,
};

use crate::{Everything, Files, Module, Object, ObjectType, Offer, Permissions, Vm};

struct NoFiles;

impl Files for NoFiles {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(name.into())
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.into()
    }

    fn real_path(&self, _: &Path) -> Option<PathBuf> {
        None
    }

    fn is_directory(&self, _: &Path) -> bool {
        false
    }

    fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
        unreachable!("there are no files")
    }

    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
}

/// Its iterator also reads it when it is dropped, so that Valgrind sees one that is dropped too late.
struct List(Vec<String>);

thread_local! {
    static ITERATORS: Cell<usize> = const { Cell::new(0) };
    static DROPPED_TEXTS: Cell<usize> = const { Cell::new(0) };
}

struct Texts<'a> {
    list: &'a List,
    rest: slice::Iter<'a, String>,
}

impl<'a> IntoIterator for &'a List {
    type Item = &'a String;
    type IntoIter = Texts<'a>;

    fn into_iter(self) -> Texts<'a> {
        assert!(self.0.first().is_none_or(|text| text != "never"), "no loop");
        ITERATORS.set(ITERATORS.get() + 1);
        Texts {
            list: self,
            rest: self.0.iter(),
        }
    }
}

impl<'a> Iterator for Texts<'a> {
    type Item = &'a String;

    fn next(&mut self) -> Option<&'a String> {
        let text = self.rest.next()?;
        assert_ne!(text, "bad", "bad text");
        Some(text)
    }
}

impl Drop for Texts<'_> {
    fn drop(&mut self) {
        ITERATORS.set(ITERATORS.get() - 1);
        let texts = &self.list.0;
        DROPPED_TEXTS.set(DROPPED_TEXTS.get() + texts.iter().map(String::len).sum::<usize>());
        assert!(!texts.iter().any(|text| text == "panics when dropped"));
    }
}

const LISTS: Module = Module {
    name: c"@rust/lists",
    functions: || {
        vec![
            Offer::new(c"new", || Object::new(List(Vec::new()))),
            Offer::new(c"push", |list: &mut List, text: &str| {
                list.0.push(text.to_owned())
            }),
            Offer::new(c"count", |list: &List| list.0.len()),
            Offer::new(c"join", |list: Object<List>| list.into_inner().0.join(" ")),
            Offer::new(c"append", |list: &mut List, other: &List| {
                list.0.extend_from_slice(&other.0)
            }),
            Offer::new(c"loops", || ITERATORS.get()),
        ]
    },
    methods_of: Some(ObjectType::of_iterable::<List, _, _>(String::clone)),
    modules: Vec::new,
    refused: Vec::new,
};

const SIZES: Module = Module {
    name: c"@rust/sizes",
    functions: || {
        vec![Offer::new(c"new", || {
            Object::new(BTreeMap::from([(1u8, u64::MAX), (2, 0)]))
        })]
    },
    methods_of: Some(ObjectType::of_iterable::<BTreeMap<u8, u64>, _, _>(
        |(name, size)| (*name, *size),
    )),
    modules: Vec::new,
    refused: Vec::new,
};

fn run(source: &str) {
    let mut vm = Vm::new().unwrap();
    vm.add_require(NoFiles, &[LISTS, SIZES], Everything)
        .unwrap();
    let start = "local lists = require('@rust/lists')
        local function list(...)
            local all = lists.new()
            for _, text in { ... } do all:push(text) end
            return all
        end
        local function fails(part, call, ...)
            local ok, message = pcall(call, ...)
            assert(not ok and string.find(message, part, 1, true), message)
        end\n";
    // The second run finds nothing of the first one, whose values the collector may still have.
    for _ in 0..2 {
        vm.run(c"@test", [start, source].concat().as_bytes())
            .unwrap();
    }
    drop(vm);
    assert_eq!(ITERATORS.get(), 0, "iterators that nothing dropped");
}

#[test]
fn a_loop_gets_every_entry_and_can_be_inside_another_one() {
    run("local found = {}
        local all = list('a', 'b')
        for one in all do
            for other in all do table.insert(found, one .. other .. all:count()) end
        end
        assert(table.concat(found, ' ') == 'aa2 ab2 ba2 bb2')
        assert(lists.loops() == 0)
        for _ in lists.new() do error('it is empty') end");
}

#[test]
fn entries_can_have_several_parts() {
    run("local found = {}
        for name, size in require('@rust/sizes').new() do
            table.insert(found, `{name}={size} {typeof(size)}`)
        end
        assert(table.concat(found, ', ') == '1=18446744073709551615 u64, 2=0 u64', table.concat(found, ', '))");
}

#[test]
fn a_change_ends_every_loop() {
    run("local all = list('a', 'b')
        fails(\"test:13: 'push' ended this loop, because it can change the List\", function()
            for _ in all do all:push('c') end
        end)
        assert(all:count() == 3)
        local steps = 0
        fails(\"'push' ended this loop\", function()
            for _ in all do
                fails(\"'push' ended this loop\", function() for _ in all do steps += 1 all:push('d') end end)
            end
        end)
        assert(steps == 1 and all:count() == 4 and lists.loops() == 0)");
}

#[test]
fn a_loop_that_was_left_holds_nothing() {
    run("local all = list('a', 'b')
        for _ in all do break end
        assert(lists.loops() == 1)
        all:push('c')
        assert(lists.loops() == 0 and all:count() == 3)
        for _ in all do break end
        assert(lists.join(all) == 'a b c' and lists.loops() == 0)");
}

#[test]
fn a_value_that_is_taken_ends_its_loops() {
    run("local all = list('a', 'b')
        fails(\"'join' ended this loop\", function() for _ in all do lists.join(all) end end)
        fails(\"invalid argument #1 to 'for' (the List is gone, 'join' took it)\", function() for _ in all do end end)");
}

#[test]
fn a_function_that_fails_for_another_reason_still_ends_loops() {
    run("local all = list('a', 'b')
        for _ in all do break end
        fails('this call uses the List already', function() all:append(all) end)
        assert(lists.loops() == 0)");
}

/// The loop alone must keep the value, and nothing must keep both.
#[test]
fn the_collector_can_come_at_any_step() {
    run("local steps = 0
        for text in list('a', 'b', 'c') do
            local garbage = {}
            for n = 1, 2000 do garbage[n] = { n } end
            for _ in list(text) do break end
            steps += 1
        end
        assert(steps == 3)
        for n = 1, 3000 do
            for text in list('d', 'e') do
                if n % 3 == 0 then break end
            end
        end
        -- Not all of the thousand that were left are still there.
        assert(lists.loops() < 1000, lists.loops())");
}

/// Each loop that was left stays in the list of the value until the collector comes.
#[test]
fn many_loops_over_one_value_stay_fast() {
    run("local all = list('a', 'b')
        for _ = 1, 100000 do for _ in all do break end end
        all:push('c')
        assert(lists.loops() == 0)");
}

#[test]
fn a_step_can_be_called_by_hand() {
    run("local all = list('a')
        local start = getmetatable(all).__iter
        fails('List expected, got number', start, 3)
        local step = start(all)
        assert(step() == 'a' and step() == nil and step() == nil)
        all:push('b')
        assert(step() == nil)
        local step = start(all)
        all:push('c')
        fails(\"'push' ended this loop\", step)
        fails(\"'push' ended this loop\", step)
        -- One that starts in a coroutine goes on elsewhere.
        local step = coroutine.wrap(function() return start(all) end)()
        assert(step() == 'a' and step() == 'b')");
}

#[test]
fn a_panic_of_the_iterator_is_an_error() {
    run(
        "fails('for: no loop', function() for _ in list('never') do end end)
        local all = list('a', 'bad', 'b')
        local found = {}
        fails('for: ', function() for text in all do table.insert(found, text) end end)
        assert(table.concat(found) == 'a')
        assert(lists.loops() == 1)
        all:push('c')
        assert(lists.loops() == 0)
        -- What one says when it is dropped is only on stderr, unless a step dropped it.
        local worst = list('panics when dropped')
        for _ in worst do break end
        worst:push('d')
        fails('for: ', function() for _ in worst do end end)
        assert(lists.loops() == 0)",
    );
}

#[test]
fn a_vm_can_close_with_loops_that_were_left() {
    run("for _ in list('a') do break end
        kept = list('panics when dropped')
        for _ in kept do break end");
}

#[test]
fn a_run_does_not_get_the_loops_of_one_before() {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"found", || Object::new(List(Vec::new())))
        .unwrap();
    vm.add_require(NoFiles, &[LISTS], Everything).unwrap();
    for _ in 0..2 {
        let source = b"local all = found()
            assert(not pcall(function() for _ in all do end end))
            require('@rust/lists')
            for _ in all do end";
        vm.run(c"@test", source).unwrap();
    }
}

#[test]
fn a_type_has_no_loops_before_the_script_has_its_module() {
    /// Allows a module inside another one once the script reads it.
    struct WhenAsked;
    impl Permissions for WhenAsked {
        fn is_allowed(&self, module: &str, _: Option<&str>) -> bool {
            module == "@rust/shop"
        }

        fn ask(&self, _: &str, _: Option<&str>, _: &str) -> Result<(), String> {
            Ok(())
        }
    }

    const SHOP: Module = Module {
        name: c"@rust/shop",
        functions: Vec::new,
        methods_of: None,
        modules: || {
            vec![Module {
                name: c"lists",
                ..LISTS
            }]
        },
        refused: Vec::new,
    };
    let mut vm = Vm::new().unwrap();
    vm.offer(c"found", || Object::new(List(Vec::new())))
        .unwrap();
    vm.add_require(NoFiles, &[SHOP], WhenAsked).unwrap();
    let source = b"local all = found()
        local shop = require('@rust/shop')
        assert(not pcall(function() for _ in all do end end))
        local _ = shop.lists
        for _ in all do end";
    vm.run(c"@test", source).unwrap();
}
