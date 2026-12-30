//! Values of a type that the script chooses, on their way into a library and back.

use std::{
    collections::{BTreeMap, HashMap, HashSet, btree_map},
    env,
    ffi::c_void,
    fmt::{self, Display},
    process::Command,
    ptr,
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
};

use neoc_module::{
    Data, ErrorCode, Item, Key, Libraries, Methods, Object, ScriptObject,
    interface::{self, List, NamedData, Payload, Returned, kind},
};

use super::{
    super::copies::NO_MEMORY_FOR_TEXTS,
    keep, keep_all, module_with,
    shop::{Load, NOTES, Shape, run, run_in, vm_with},
};
use crate::{Limits, NativeModule, Vm, tests::ALLOCATIONS_LEFT};

/// The functions of one map, for the items of a library and for those of this program. Both must behave the same.
macro_rules! map_functions {
    ($Item:ty, $Key:ident) => {
        struct Stock(BTreeMap<$Item, $Item>);

        fn map() -> Object<Stock> {
            Object::new(Stock(BTreeMap::new()))
        }

        fn insert(map: &mut Stock, key: $Key, value: $Item) -> Option<$Item> {
            map.0.insert(key.0, value)
        }

        fn get(map: &Stock, key: $Key) -> Option<$Item> {
            map.0.get(&key.0).cloned()
        }

        fn key_at(map: &Stock, place: u32) -> Option<$Item> {
            map.0.keys().nth(place as usize - 1).cloned()
        }

        fn hashed(map: &Stock, key: $Key) -> Option<$Item> {
            let hashed: HashMap<_, _> = map.0.iter().collect();
            hashed.get(&key.0).map(|&value| value.clone())
        }

        fn distinct(one: $Item, other: $Item) -> u32 {
            HashSet::from([one, other]).len() as u32
        }

        fn same(one: $Item, other: $Item) -> bool {
            one == other
        }

        fn echo(value: $Item) -> $Item {
            value
        }

        fn key(key: $Key) -> $Item {
            key.0
        }

        fn first(map: &Stock) -> Option<($Item, $Item)> {
            let (key, value) = map.0.first_key_value()?;
            Some((key.clone(), value.clone()))
        }

        fn pop_first(map: &mut Stock) -> Option<($Item, $Item)> {
            map.0.pop_first()
        }

        fn swapped(one: $Item, other: $Item) -> ($Item, $Item) {
            (other, one)
        }

        fn found(map: &Stock, key: $Key) -> ($Item, Option<$Item>) {
            let value = map.0.get(&key.0).cloned();
            (key.0, value)
        }
    };
}

mod in_a_library {
    use super::*;

    map_functions!(Item, Key);

    impl ScriptObject for Stock {
        const NAME: &'static str = "Stock";
    }

    pub fn libraries() -> Libraries {
        static MADE: OnceLock<Libraries> = OnceLock::new();
        *MADE.get_or_init(|| {
            neoc_module::Module::new()
                .function("map", map)
                .function("insert", insert)
                .function("get", get)
                .function("key_at", key_at)
                .function("hashed", hashed)
                .function("distinct", distinct)
                .function("same", same)
                .function("echo", echo)
                .function("key", key)
                .function("first", first)
                .function("pop_first", pop_first)
                .function("swapped", swapped)
                .function("found", found)
                .function("u64", |number: u64| number)
                .function("i64", |number: i64| number)
                .into_libraries()
        })
    }
}

mod built_in {
    use super::{BTreeMap, HashMap, HashSet};
    use crate::{Item, Key, Object, Vm};

    map_functions!(Item, Key);

    pub fn offer(vm: &mut Vm) {
        vm.offer(c"map", map).unwrap();
        vm.offer(c"insert", insert).unwrap();
        vm.offer(c"get", get).unwrap();
        vm.offer(c"key_at", key_at).unwrap();
        vm.offer(c"hashed", hashed).unwrap();
        vm.offer(c"distinct", distinct).unwrap();
        vm.offer(c"same", same).unwrap();
        vm.offer(c"echo", echo).unwrap();
        vm.offer(c"key", key).unwrap();
        vm.offer(c"first", first).unwrap();
        vm.offer(c"pop_first", pop_first).unwrap();
        vm.offer(c"swapped", swapped).unwrap();
        vm.offer(c"found", found).unwrap();
        vm.offer(c"u64", |number: u64| number).unwrap();
        vm.offer(c"i64", |number: i64| number).unwrap();
    }
}

/// Run against both, with the functions in `native`.
const CASES: &str = r##"
    local u64, i64 = native.u64, native.i64
    -- In their order, with no two that are equal.
    local all = {
        false, true, -math.huge, i64(-9007199254740992) - i64(1), -2.5, i64(-2), -0.5, 0, 0.5, u64(1), 1.5,
        9007199254740992, u64(9007199254740992) + u64(1), u64(0) + 18446744073709549568, u64(0) + 18446744073709549568 + u64(2047),
        1e300, math.huge,
        "", "\0", "a", "a\0", "b", string.rep("long\0", 100000), "\xff", "\xff\0",
    }
    local function check(value)
        local back = native.echo(value)
        assert(typeof(back) == typeof(value) and rawequal(back, value), tostring(value))
        return back
    end
    for _, value in all do check(value) end
    for _, value in { 5, u64(5), i64(5), i64(-5), u64(0) - u64(0) } do check(value) end
    assert(1 / native.echo(-0) == -math.huge and 1 / native.echo(0) == math.huge)
    local nan = native.echo(0 / 0)
    assert(nan ~= nan)

    assert(native.same(5, u64(5)) and native.same(u64(5), i64(5)) and native.same(0, -0) and native.same(0 / 0, 0 / 0))
    assert(native.same("\xff", "\xff") and not native.same(5, "5") and not native.same(1, true))
    assert(not native.same(u64(9007199254740992) + u64(1), 9007199254740993))
    assert(native.same(u64(9007199254740992), 9007199254740993))
    assert(native.distinct(5, u64(5)) == 1 and native.distinct(i64(5), 5) == 1 and native.distinct(0, -0) == 1)
    assert(native.distinct(5, "5") == 2 and native.distinct(u64(9007199254740992) + u64(1), 9007199254740992) == 2)

    local map = native.map()
    for place = #all, 1, -1 do assert(native.insert(map, all[place], all[#all + 1 - place]) == nil) end
    for place, item in all do
        local key, value = native.key_at(map, place), all[#all + 1 - place]
        assert(typeof(key) == typeof(item) and rawequal(key, item), tostring(item))
        assert(rawequal(native.get(map, item), value) and rawequal(native.hashed(map, item), value), tostring(item))
    end
    assert(native.key_at(map, #all + 1) == nil and native.get(map, "none") == nil)
    for _, pair in { { 5, u64(5) }, { i64(7), u64(7) }, { -3, i64(-3) } } do
        native.insert(map, pair[1], "first")
        assert(native.get(map, pair[2]) == "first" and native.hashed(map, pair[2]) == "first")
        assert(native.insert(map, pair[2], "second") == "first")
    end
    assert(native.insert(map, "nan", 0 / 0) == nil)
    assert(native.get(map, "nan") ~= native.get(map, "nan"))

    local one, other = native.swapped("\xff", u64(5))
    assert(rawequal(one, u64(5)) and other == "\xff")
    local found, missing = native.found(map, "none")
    assert(found == "none" and missing == nil and select("#", native.found(map, "none")) == 2)
    local pairs_of = native.map()
    assert(select("#", native.first(pairs_of)) == 1 and native.first(pairs_of) == nil and native.pop_first(pairs_of) == nil)
    for n = 3, 1, -1 do native.insert(pairs_of, "key " .. n, string.rep(tostring(n), 1000)) end
    for n = 1, 3 do
        local key, value = native.first(pairs_of)
        assert(key == "key " .. n and value == string.rep(tostring(n), 1000))
        local popped, its_value = native.pop_first(pairs_of)
        assert(popped == key and its_value == value)
    end
    assert(native.first(pairs_of) == nil)

    local function refused(...)
        local works, problem = pcall(...)
        assert(not works)
        note(problem)
    end
    for _, value in { {}, print, map, buffer.create(1), vector.create(1, 2, 3), coroutine.create(print), newproxy() } do
        refused(native.echo, value)
        refused(native.key, value)
        refused(native.insert, map, value, 1)
        refused(native.insert, map, 1, value)
    end
    refused(native.echo, nil)
    refused(native.echo)
    refused(native.key, nil)
    refused(native.key)
    refused(native.key, 0 / 0)
    refused(native.insert, map, 0 / 0, 1)
    refused(native.insert, map, 1, nil)
    refused(native.insert, map, 1)
    refused(native.same, 1, {})
"##;

#[test]
fn items_of_a_library_behave_as_those_that_are_built_in() {
    NOTES.take();
    run(in_a_library::libraries(), CASES).unwrap();
    let of_library = NOTES.take();

    let mut vm = Vm::new().unwrap();
    built_in::offer(&mut vm);
    vm.offer(c"note", |text: &str| {
        NOTES.with_borrow_mut(|notes| notes.push(text.to_owned()));
    })
    .unwrap();
    let names =
        "map insert get key_at hashed distinct same echo key first pop_first swapped found u64 i64";
    let fields: Vec<_> = names
        .split(' ')
        .map(|name| format!("{name} = {name}"))
        .collect();
    let script = format!("local native = {{ {} }} {CASES}", fields.join(", "));
    vm.run(c"@main.luau", script.as_bytes()).unwrap();
    let of_program = NOTES.take();

    assert_eq!(of_library, of_program);
    assert_eq!(of_library.len(), 7 * 4 + 9);
    for expected in [
        "invalid argument #1 to 'echo' (boolean, number, string, u64 or i64 expected, got table)",
        "invalid argument #1 to 'echo' (boolean, number, string, u64 or i64 expected, got Stock)",
        "missing argument #1 to 'echo' (boolean, number, string, u64 or i64 expected)",
        "invalid argument #2 to 'insert' (NaN cannot be compared)",
        "invalid argument #1 to 'key' (NaN cannot be compared)",
    ] {
        assert!(
            of_library.iter().any(|problem| problem.ends_with(expected)),
            "{expected}: {of_library:#?}"
        );
    }
}

fn data(kind: u32, payload: Payload) -> interface::Data {
    interface::Data { kind, payload }
}

fn number_data(kind: u32, unsigned: u64) -> interface::Data {
    data(kind, Payload { unsigned })
}

fn text_data(kind: u32, text: &'static [u8]) -> interface::Data {
    let text = List::new(text);
    data(kind, Payload { text })
}

/// What a result of a hand-built library can point to. The argument says which one.
const GOOD: usize = 6;

fn results() -> &'static [interface::Data] {
    static RESULTS: OnceLock<usize> = OnceLock::new();
    let first = *RESULTS.get_or_init(|| {
        let list = |items| data(kind::LIST, Payload { list: items });
        let mut results = vec![
            number_data(kind::BOOL, 7),
            data(kind::F64, Payload { number: 2.5 }),
            text_data(kind::TEXT, b"pears"),
            text_data(kind::BYTES, b"\xff\0"),
            number_data(kind::U64, u64::MAX),
            data(kind::I64, Payload { signed: i64::MIN }),
        ];
        assert_eq!(results.len(), GOOD);
        results.push(list(List::new(&[])));
        results.push(data(
            kind::MAP,
            Payload {
                map: List::new(&[]),
            },
        ));
        for wrong in [
            kind::NOTHING,
            kind::ERROR,
            kind::PANIC,
            kind::U8,
            kind::U32,
            kind::USIZE,
            kind::I32,
            kind::ISIZE,
            kind::LIST_OF_TEXT,
            kind::DATA,
            kind::OBJECT,
            kind::ITEM,
            kind::OPTIONAL_ITEM,
            kind::KEY,
            99,
        ] {
            results.push(number_data(wrong, 0));
        }
        keep_all(results).as_ptr().addr()
    });
    // SAFETY: as many as were made, which are kept and never change.
    unsafe {
        let first = ptr::with_exposed_provenance::<interface::Data>(first);
        std::slice::from_raw_parts(first, GOOD + 17)
    }
}

/// Returns the `KIND` with the data that the argument names, or with null after the last one.
unsafe extern "C" fn gives<const KIND: u32>(arguments: *const Payload, result: *mut Returned) {
    let all = results();
    // SAFETY: called with one `u32` and room for a result.
    unsafe {
        let chosen = all.get((*arguments).unsigned as usize);
        (*result).kind = KIND;
        (*result).payload.data = chosen.map_or(ptr::null(), ptr::from_ref);
    }
}

#[test]
fn what_an_item_of_a_library_points_to_is_checked() {
    results().as_ptr().expose_provenance();
    let script = |nothing_is_nil: bool| {
        let count = results().len();
        format!(
            r#"
            local expected = {{ true, 2.5, "pears", "\xff\0", "18446744073709551615", "-9223372036854775808" }}
            local types = {{ "boolean", "number", "string", "string", "u64", "i64" }}
            for place = 0, {count} do
                local works, result = pcall(native.f, place)
                if place < 6 then
                    assert(works and typeof(result) == types[place + 1], `{{place}}: {{result}}`)
                    if place >= 4 then result = tostring(result) end
                    assert(result == expected[place + 1], place)
                elseif {nothing_is_nil} and place == 8 then
                    assert(works and result == nil, result)
                else
                    assert(not works and string.find(result, "'f' did not return what its module says", 1, true), `{{place}}: {{result}}`)
                end
            end
            "#
        )
    };
    // The script makes no integer itself, so only the result can have made the types known.
    let item = module_with(b"f", &[kind::U32], kind::ITEM, gives::<{ kind::ITEM }>);
    super::run(item, &script(false)).unwrap();
    let optional = module_with(
        b"f",
        &[kind::U32],
        kind::OPTIONAL_ITEM,
        gives::<{ kind::OPTIONAL_ITEM }>,
    );
    super::run(optional, &script(true)).unwrap();
}

#[test]
fn an_integer_in_plain_data_is_refused() {
    unsafe extern "C" fn integer_inside(arguments: *const Payload, result: *mut Returned) {
        // SAFETY: called with one `u32` and room for a result. What is kept is there forever.
        unsafe {
            let of = (*arguments).unsigned as u32;
            let items = keep_all(vec![number_data(of, 1)]);
            let list = data(
                kind::LIST,
                Payload {
                    list: List::new(items),
                },
            );
            (*result).kind = kind::DATA;
            (*result).payload.data = keep_all(vec![list]).as_ptr();
        }
    }
    unsafe extern "C" fn integer_in_error(arguments: *const Payload, result: *mut Returned) {
        // SAFETY: as above.
        unsafe {
            let of = (*arguments).unsigned as u32;
            let named = NamedData {
                name: List::new(b"count"),
                value: number_data(of, 1),
            };
            (*result).kind = kind::ERROR;
            (*result).payload.map = List::new(keep_all(vec![named]));
        }
    }
    let script = format!(
        r#"
        for _, of in {{ {}, {} }} do
            local _, problem = pcall(native.f, of)
            assert(string.find(tostring(problem), "'f' did not return what its module says", 1, true), tostring(problem))
        end
        "#,
        kind::U64,
        kind::I64
    );
    let in_list = module_with(b"f", &[kind::U32], kind::DATA, integer_inside);
    super::run(in_list, &script).unwrap();
    let in_error = module_with(b"f", &[kind::U32], kind::DATA, integer_in_error);
    super::run(in_error, &script).unwrap();
}

#[test]
fn a_key_is_only_an_argument_and_an_optional_item_only_a_result() {
    let shape = |parameters, result| Shape {
        name: "f",
        parameters,
        result,
        flags: 0,
    };
    let load = |shape: Shape, library: Load| {
        // SAFETY: it is as the interface says, apart from what must be refused.
        let loaded = unsafe {
            match library {
                Load::V1(module) => NativeModule::new(module),
                Load::V2(library) => NativeModule::new_v2(library),
            }
        };
        (shape.parameters.to_vec(), shape.result, loaded.err())
    };
    let both = |shape: Shape| [load(shape, shape.v1()), load(shape, shape.v2(0))];
    for fine in [
        shape(&[kind::ITEM], kind::ITEM),
        shape(&[kind::KEY], kind::OPTIONAL_ITEM),
    ] {
        for (parameters, result, error) in both(fine) {
            assert_eq!(error, None, "{parameters:?} {result}");
        }
    }
    for wrong in [
        shape(&[kind::OPTIONAL_ITEM], kind::NOTHING),
        shape(&[], kind::KEY),
    ] {
        for (parameters, result, error) in both(wrong) {
            let newer = "'f' needs a newer version of neoc";
            assert_eq!(error.as_deref(), Some(newer), "{parameters:?} {result}");
        }
    }
}

#[test]
fn a_library_gets_each_item_as_the_kind_that_it_is() {
    unsafe extern "C" fn kind_of(arguments: *const Payload, result: *mut Returned) {
        // SAFETY: called with one item and room for a result.
        unsafe {
            (*result).kind = kind::U32;
            (*result).payload.unsigned = (*(*arguments).data).kind.into();
        }
    }
    let script = format!(
        r#"
        assert(native.f(true) == {} and native.f(1) == {} and native.f("pears") == {} and native.f("\xff") == {})
        "#,
        kind::BOOL,
        kind::F64,
        kind::TEXT,
        kind::BYTES
    );
    super::run(
        module_with(b"f", &[kind::ITEM], kind::U32, kind_of),
        &script,
    )
    .unwrap();
}

#[test]
fn a_text_of_an_item_that_comes_back_has_the_limit_of_plain_data() {
    run(
        in_a_library::libraries(),
        r#"
        assert(#native.echo(string.rep("x", 1048576)) == 1048576)
        local _, problem = pcall(native.echo, string.rep("x", 1048577))
        assert(string.find(problem, "the native module made more than 1048576 bytes of text", 1, true), problem)
        "#,
    )
    .unwrap();
}

/// A map as an author would make one.
struct Basket {
    map: BTreeMap<Item, Item>,
    freed: &'static AtomicU32,
}

impl Drop for Basket {
    fn drop(&mut self) {
        self.freed.fetch_add(1, Ordering::Relaxed);
    }
}

impl<'a> IntoIterator for &'a Basket {
    type Item = &'a Item;
    type IntoIter = btree_map::Keys<'a, Item, Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.map.keys()
    }
}

impl ScriptObject for Basket {
    const NAME: &'static str = "Basket";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods
            .add("insert", |basket: &mut Basket, key: Key, value: Item| {
                basket.map.insert(key.0, value)
            })
            .add("get", |basket: &Basket, key: Key| {
                basket.map.get(&key.0).cloned()
            })
            .add("remove", |basket: &mut Basket, key: Key| {
                basket.map.remove(&key.0)
            })
            .add("len", |basket: &Basket| basket.map.len() as u32)
            .iterable(Item::clone)
    }
}

/// Takes the basket, and returns how many entries it had with the new one.
fn finish(basket: Object<Basket>, key: Key, value: Item) -> u32 {
    let mut basket = basket.into_inner();
    basket.map.insert(key.0, value);
    basket.map.len() as u32
}

#[test]
fn a_container_of_a_library_is_looped_over_and_freed_once() {
    static FREED: AtomicU32 = AtomicU32::new(0);
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    let libraries = *LIBRARIES.get_or_init(|| {
        let open = || {
            Object::new(Basket {
                map: BTreeMap::new(),
                freed: &FREED,
            })
        };
        neoc_module::Module::new()
            .function("open", open)
            .function("finish", finish)
            .function("freed", || FREED.load(Ordering::Relaxed))
            .into_libraries()
    });
    run(
        libraries,
        r#"
        local kept = native.open()
        assert(kept:insert("pears", 3) == nil and kept:insert("pears", 5) == 3 and kept:get("pears") == 5)
        kept:insert(2, "two")
        kept:insert(true, false)
        assert(kept:remove("none") == nil and kept:len() == 3)
        local keys = {}
        for key in kept do
            assert(kept:get(key) ~= nil)
            table.insert(keys, key)
        end
        assert(#keys == 3 and keys[1] == true and keys[2] == 2 and keys[3] == "pears")
        local _, problem = pcall(function()
            for key in kept do kept:insert("plums", 1) end
        end)
        assert(string.find(problem, "'insert' ended this loop", 1, true), problem)
        assert(kept:remove("plums") == 1)

        local taken = native.open()
        taken:insert(1, 1)
        for _, wrong in {
            { native.finish, taken, {}, 1 },
            { native.finish, taken, 0 / 0, 1 },
            { native.finish, taken, 1, print },
            { native.finish, taken, 1 },
        } do
            assert(not pcall(table.unpack(wrong)))
        end
        assert(native.freed() == 0 and taken:len() == 1)
        assert(native.finish(taken, "pears", 2) == 2 and native.freed() == 1)
        local _, problem = pcall(taken.len, taken)
        assert(string.find(problem, "the Basket is gone, 'finish' took it", 1, true), problem)

        native.open():insert("forgotten", string.rep("x", 1000))
        for _ = 1, 1000000 do
            if native.freed() > 1 then break end
            table.create(100)
        end
        assert(native.freed() == 2, native.freed())
        "#,
    )
    .unwrap();
    assert_eq!(FREED.load(Ordering::Relaxed), 3);
}

/// A map that a script loops over with its keys and values.
struct Shelf {
    map: BTreeMap<Item, Item>,
    /// A step at this value fails.
    rotten: Item,
    /// The loop gives no value for this one.
    hidden: Item,
}

/// Each entry says too what to do with its value.
struct Jars<'a> {
    shelf: &'a Shelf,
    rest: btree_map::Iter<'a, Item, Item>,
}

impl<'a> Iterator for Jars<'a> {
    type Item = (&'a Shelf, &'a Item, &'a Item);

    fn next(&mut self) -> Option<Self::Item> {
        let (key, value) = self.rest.next()?;
        Some((self.shelf, key, value))
    }
}

impl<'a> IntoIterator for &'a Shelf {
    type Item = (&'a Shelf, &'a Item, &'a Item);
    type IntoIter = Jars<'a>;

    fn into_iter(self) -> Jars<'a> {
        Jars {
            shelf: self,
            rest: self.map.iter(),
        }
    }
}

struct Rotten;

impl Display for Rotten {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("it is rotten")
    }
}

impl ErrorCode for Rotten {
    fn code(&self) -> &str {
        "rotten"
    }
}

impl ScriptObject for Shelf {
    const NAME: &'static str = "Shelf";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods
            .add("insert", |shelf: &mut Shelf, key: Key, value: Item| {
                shelf.map.insert(key.0, value)
            })
            .add("len", |shelf: &Shelf| shelf.map.len() as u32)
            .iterable(|(shelf, key, value): (&Shelf, &Item, &Item)| {
                if *value == shelf.rotten {
                    return Err(Rotten);
                }
                let value = (*value != shelf.hidden).then(|| value.clone());
                Ok((key.clone(), value))
            })
    }
}

#[test]
fn a_loop_gives_a_key_and_a_value() {
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    let libraries = *LIBRARIES.get_or_init(|| {
        let open = |rotten: Item, hidden: Item| {
            Object::new(Shelf {
                map: BTreeMap::new(),
                rotten,
                hidden,
            })
        };
        neoc_module::Module::new()
            .function("open", open)
            .function("u64", |number: u64| number)
            .into_libraries()
    });
    run(
        libraries,
        r#"
        local u64 = native.u64
        local shelf = native.open("rotten", "hidden")
        for _ in shelf do error("it is empty") end
        shelf:insert("pears", 3)
        shelf:insert(u64(2), "ÿ")
        shelf:insert("plums", "hidden")
        shelf:insert("quinces", string.rep("x", 1000))
        local found = {}
        for key, value in shelf do
            assert(shelf:len() == 4)
            table.insert(found, table.pack(key, value))
        end
        assert(#found == 4 and found[1].n == 2 and typeof(found[1][1]) == "u64" and found[1][2] == "ÿ")
        assert(found[2][1] == "pears" and found[2][2] == 3 and found[3][1] == "plums" and found[3][2] == nil)
        assert(found[4][1] == "quinces" and found[4][2] == string.rep("x", 1000))

        for key, value in shelf do break end
        local ok, problem = pcall(function()
            for key, value in shelf do shelf:insert("apples", 1) end
        end)
        assert(not ok and string.find(problem, "'insert' ended this loop", 1, true), problem)

        shelf:insert("raspberries", "rotten")
        local seen = 0
        local ok, problem = pcall(function()
            for key, value in shelf do seen += 1 end
        end)
        assert(not ok and problem.code == "rotten" and seen == 5, seen)
        assert(shelf:len() == 6)
        "#,
    )
    .unwrap();
}

#[test]
fn a_function_on_another_thread_takes_and_returns_items() {
    static MODULE: OnceLock<Libraries> = OnceLock::new();
    let libraries = *MODULE.get_or_init(|| {
        #[expect(clippy::too_many_arguments)]
        #[rustfmt::skip]
        fn take_all(_: Item, _: Item, _: Item, _: Item, _: Item, _: Item, _: Item, _: Key) {}
        neoc_module::Module::new()
            .function_on_thread("echo", |value: Item| value)
            .function_on_thread("maybe", |key: Key, value: Item| {
                (key.0 == value).then_some(value)
            })
            .function_on_thread("take_all", take_all)
            .into_libraries()
    });
    let mut vm = vm_with(vec![("native", Load::V2(libraries.v2))]);
    vm.limit(Limits {
        memory: Some(16 << 20),
        ..Limits::default()
    });
    run_in(
        &mut vm,
        r#"
        for _, value in { true, 2.5, "pears", "\xff\0", string.rep("x", 1048576) } do
            assert(native.echo(value) == value)
        end
        assert(native.maybe(1, 1) == 1 and native.maybe(1, 2) == nil)
        assert(not pcall(native.maybe, 0 / 0, 1))
        -- Only the call has this text.
        assert(native.echo(string.rep("pears", 1000)) == string.rep("pears", 1000))
        local text = string.rep("y", 1048576)
        native.take_all(text, 1, 1, 1, 1, 1, 1, 1)
        -- The script has the text once, but the copies of the call have it eight times, and the last one as a key.
        text = string.rep("z", 3145728)
        local _, problem = pcall(native.take_all, text, text, text, text, text, text, text, text)
        assert(problem == "no memory for the arguments of this call: with what the script and its waiting calls hold, that is more than the limit of 16 MiB", problem)
        "#,
    )
    .unwrap();
}

/// Valgrind sees what leaks, and what is freed twice.
#[test]
fn a_text_without_memory_for_its_copy_is_an_error_and_the_result_is_freed() {
    static MADE: AtomicU32 = AtomicU32::new(0);
    static FREED: AtomicU32 = AtomicU32::new(0);
    static MODULE: OnceLock<Libraries> = OnceLock::new();

    unsafe extern "C" fn free(owner: *mut c_void) {
        // SAFETY: `long_text` made it, and this is called once.
        drop(unsafe { Box::from_raw(owner.cast::<(interface::Data, Vec<u8>)>()) });
        FREED.fetch_add(1, Ordering::Relaxed);
    }

    /// A text that Luau does not have yet, so it needs memory for it.
    unsafe extern "C" fn long_text(_: *const Payload, result: *mut Returned) {
        let text = format!("{:2000}", MADE.fetch_add(1, Ordering::Relaxed)).into_bytes();
        let list = List::new(&text);
        let owner = Box::into_raw(Box::new((data(kind::TEXT, Payload { text: list }), text)));
        ALLOCATIONS_LEFT.set(Some(0));
        // SAFETY: `neoc` passes a place for the result, and the owner stays until it is freed.
        unsafe {
            result.write(Returned {
                kind: kind::ITEM,
                payload: Payload {
                    data: &raw const (*owner).0,
                },
                free: Some(free),
                owner: owner.cast(),
            });
        }
    }

    let module = module_with(b"f", &[], kind::ITEM, long_text);
    let libraries = *MODULE.get_or_init(|| {
        neoc_module::Module::new()
            .function("refuse_no_more", || ALLOCATIONS_LEFT.set(None))
            .into_libraries()
    });
    let hand = keep(module);
    let mut vm = vm_with(vec![
        ("native", Load::V1(hand)),
        ("other", Load::V2(libraries.v2)),
    ]);
    run_in(
        &mut vm,
        r#"
        local refuse_no_more = require('./other').refuse_no_more
        local kept, refused = {}, 0
        for n = 1, 2000 do
            local ok, result = pcall(native.f)
            refuse_no_more()
            if ok then
                kept[n] = result
            else
                assert(result == "not enough memory", result)
                refused += 1
            end
        end
        assert(refused > 5, refused)
        "#,
    )
    .unwrap();
    assert_eq!(MADE.load(Ordering::Relaxed), 2000);
    assert_eq!(FREED.load(Ordering::Relaxed), 2000);
}

#[test]
fn a_text_that_the_system_has_no_memory_for_is_an_error_before_the_call() {
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    let libraries = *LIBRARIES.get_or_init(|| {
        neoc_module::Module::new()
            .function("refuse", |refuses: bool| NO_MEMORY_FOR_TEXTS.set(refuses))
            .function_on_thread("item", |value: Item| value)
            .function_on_thread("text", |text: &str| text.len() as u32)
            .function("data", |data: Data| data)
            .into_libraries()
    });
    run(
        libraries,
        r#"
        native.refuse(true)
        for name, value in { item = "pears", text = "pears", data = { "pears" } } do
            local ok, problem = pcall(native[name], value)
            assert(not ok and problem == "not enough memory", `{name}: {problem}`)
        end
        assert(native.item(5) == 5)
        native.refuse(false)
        assert(native.item("pears") == "pears" and native.text("pears") == 5 and native.data({ "pears" })[1] == "pears")
        "#,
    )
    .unwrap();
}

/// Why a native module has no function such as `Vec::with_capacity`: a library cannot turn a lack of memory into an error after the
/// fact. Where it asks first, as the source of `module-bindgen` does before a container grows, the script gets an error.
#[test]
fn a_library_without_memory_ends_the_process_unless_it_asks_first() {
    /// Set for the process that is to end.
    const ENDS: &str = "NEOC_TEST_ENDS_THE_PROCESS";
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    let libraries = *LIBRARIES.get_or_init(|| {
        neoc_module::Module::new()
            .function("with_capacity", |count: u64| {
                Vec::<u8>::with_capacity(count as usize).capacity() as u64
            })
            // What the functions that ask for a container do.
            .function("asked_first", |count: u64| {
                if !neoc_module::has_room(count as usize) {
                    neoc_module::raise_no_memory();
                }
                Vec::<u8>::with_capacity(count as usize).capacity() as u64
            })
            .into_libraries()
    });
    if env::var_os(ENDS).is_some() {
        let ended = run(libraries, "native.with_capacity(1e15)");
        unreachable!("{ended:?}");
    }
    run(
        libraries,
        r#"
        local ok, problem = pcall(native.asked_first, 1e15)
        assert(not ok and problem == "asked_first: not enough memory", problem)
        "#,
    )
    .unwrap();

    let name =
        "native::tests::items::a_library_without_memory_ends_the_process_unless_it_asks_first";
    let mut tests = Command::new(env::current_exe().unwrap());
    tests.args([name, "--exact", "--nocapture"]).env(ENDS, "1");
    let output = tests.output().unwrap();
    let printed = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{printed}");
    assert!(
        printed.contains("memory allocation of 1000000000000000 bytes failed"),
        "{printed}"
    );
}
