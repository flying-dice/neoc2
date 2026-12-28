//! What a script can do with Luau itself: parse, compile and load a source, and find the file behind a `require`.
//!
//! The functions are those that Lute 1.0.0 has in `@lute/luau`, with the same arguments and results. Some
//! sources are errors only here. The top of `syntax.cpp` in the crate `luau-sys` has the differences.

use std::{cell::Cell, ffi::c_int};

use luau_sys::*;

use crate::{limits, loaded, require::resolve_module, state::NativeFunction, vm::Offer};

thread_local! {
    /// How much more Luau's parser and compiler may take for the scripts of this thread, so that a source cannot fill the
    /// memory of the computer. It is enough for an ordinary source of 16 MB.
    static LEFT_FOR_TOOLS: Cell<usize> = const { Cell::new(1 << 30) };
}

/// Counts what Luau's parser and compiler take, also for the [limit](crate::Limits::memory) of the script. With too little left, a script gets
/// the error "not enough memory".
const COUNTER_FOR_TOOLS: lute_NativeMemory = {
    unsafe extern "C" fn take(l: *mut lua_State, size: usize) -> bool {
        // First, because a script can catch the error for too little left, but must not go on over its own limit.
        // SAFETY: only a tool that a script has called asks for it.
        if !unsafe { limits::count_memory(l, size) } {
            return false;
        }
        let Some(left) = LEFT_FOR_TOOLS.get().checked_sub(size) else {
            // SAFETY: as above, and it was just counted.
            unsafe { limits::uncount_memory(l, size) };
            return false;
        };
        LEFT_FOR_TOOLS.set(left);
        true
    }

    unsafe extern "C" fn give_back(l: *mut lua_State, size: usize) {
        // SAFETY: as above, and it is what `take` has counted.
        unsafe { limits::uncount_memory(l, size) };
        LEFT_FOR_TOOLS.set(LEFT_FOR_TOOLS.get() + size);
    }

    lute_NativeMemory { take, give_back }
};

/// Lute's `parse`, `parseExpr`, `compile`, `load` and `resolveModule`, and the `create` of its `span`. For a [`Module`](crate::Module).
pub fn luau_functions() -> Vec<Offer> {
    let function = |call| NativeFunction { call, resume: None };
    // SAFETY: all of them are made for scripts to call, and check their arguments.
    unsafe {
        vec![
            Offer::without_integers(c"parse", function(parse)),
            Offer::without_integers(c"parseExpr", function(parse_expression)),
            Offer::without_integers(c"create", function(lute_create_span)),
            Offer::without_integers(c"compile", function(compile)),
            Offer::without_integers(c"load", function(load)),
            Offer::without_integers(c"resolveModule", function(resolve_module)),
        ]
    }
}

unsafe extern "C-unwind" fn parse(l: *mut lua_State) -> c_int {
    // SAFETY: called by a script, whose arguments it checks.
    unsafe { lute_parse(l, COUNTER_FOR_TOOLS) }
}

unsafe extern "C-unwind" fn parse_expression(l: *mut lua_State) -> c_int {
    // SAFETY: called by a script, whose arguments it checks.
    unsafe { lute_parse_expression(l, COUNTER_FOR_TOOLS) }
}

unsafe extern "C-unwind" fn compile(l: *mut lua_State) -> c_int {
    // SAFETY: called by a script, whose arguments it checks.
    unsafe { lute_compile(l, COUNTER_FOR_TOOLS) }
}

unsafe extern "C-unwind" fn load(l: *mut lua_State) -> c_int {
    // SAFETY: called by a script, whose arguments it checks. Then the function is on top.
    unsafe {
        lute_load(l);
        loaded::remember(l);
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Everything, Files, Module, Vm,
        tests::{memory_limit, time_limit},
    };
    use std::{
        io,
        path::{Path, PathBuf},
        time::Duration,
    };

    const LUAU: Module = Module {
        name: c"@test/luau",
        functions: luau_functions,
        methods_of: None,
        modules: Vec::new,
        refused: Vec::new,
    };

    /// `/shop/main.luau`, `/shop/pears.luau` and `/shop/key`. The second is no source that Luau could load. The home folder is `/shop` too.
    struct Shop;

    /// Only a host with files of its own can have one with a zero byte.
    const ODD_FILE: &str = "/shop/odd\0/pears.luau";

    impl Files for Shop {
        fn locate(&self, name: &Path) -> Option<PathBuf> {
            Some(match name.strip_prefix("~") {
                Ok(rest) => Path::new("/shop").join(rest),
                Err(_) if name == Path::new("odd") => ODD_FILE.into(),
                Err(_) => name.into(),
            })
        }
        fn name(&self, file: &Path) -> PathBuf {
            file.into()
        }
        fn real_path(&self, file: &Path) -> Option<PathBuf> {
            let is_there = [
                "/shop/main.luau",
                "/shop/pears.luau",
                "/shop/key",
                "/shop/.luaurc",
                ODD_FILE,
            ]
            .map(Path::new)
            .contains(&file);
            is_there.then(|| file.into())
        }
        fn is_directory(&self, path: &Path) -> bool {
            path == Path::new("/shop") || path == Path::new("/")
        }
        fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
            Ok(if file.ends_with(".luaurc") {
                br#"{ "aliases": { "home": "~\\pears", "root": "/shop/none/../pears" } }"#.into()
            } else {
                b"this is no Luau".into()
            })
        }
        fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
            None
        }
    }

    #[track_caller]
    fn run(source: &str) {
        let mut vm = Vm::new().unwrap();
        vm.add_require(Shop, &[LUAU], Everything).unwrap();
        let source = format!("local luau = require('@test/luau') {source}");
        vm.run(c"@/shop/main.luau", source.as_bytes()).unwrap();
    }

    #[test]
    fn a_module_resolves_to_its_path_and_is_not_loaded() {
        run("local from = '@/shop/main.luau'
            for _ = 1, 2 do
                assert(luau.resolveModule('./pears', from) == '/shop/pears.luau')
                assert(luau.resolveModule('@self', from) == '/shop/main.luau')
                assert(luau.resolveModule('./', from) == '/shop')
                assert(luau.resolveModule('@home', from) == '/shop/pears.luau')
                assert(luau.resolveModule('@root', from) == '/shop/pears.luau')
            end
            for problem, arguments in {
                ['could not resolve child component \"plums\"'] = { './plums', from },
                ['requirer chunkname must start with \\'@\\''] = { './pears', '=from no file' },
                ['could not reset to requiring context'] = { './pears', '@/shop/plums.luau' },
                ['@test is not a valid alias'] = { '@test/luau', from },
                ['missing argument #2 to \\'resolveModule\\' (string expected)'] = { './pears' },
            } do
                local is_found, answer = pcall(luau.resolveModule, table.unpack(arguments))
                assert(not is_found and answer == problem, answer)
            end
            assert(not pcall(luau.resolveModule, '@self', '@odd'))
            assert(not pcall(require, './pears'))
            assert(require('@test/luau') == luau)");
    }

    /// The tree has the address of each local as a key, and these have the metatable that integers have.
    #[test]
    fn a_key_of_a_local_has_a_text_beside_integers() {
        let mut vm = Vm::new().unwrap();
        vm.add_require(Shop, &[LUAU], Everything).unwrap();
        vm.offer(c"u64", |number: f64| number as u64).unwrap();
        let source = b"assert(tostring(u64(3)) == '3')
            local keys = 0
            for key in require('@test/luau').parse('local pears = 3') do
                if type(key) == 'userdata' then
                    keys += 1
                    assert(string.match(tostring(key), '^userdata: 0x%x+$'), tostring(key))
                end
            end
            assert(keys == 1)";
        vm.run(c"@/shop/main.luau", source).unwrap();
    }

    /// Scripts can ask for any path, so they must not learn which files are there.
    #[test]
    fn a_file_that_is_no_module_resolves_as_a_missing_one() {
        run("local function answer(name)
                local is_there, answer = pcall(luau.resolveModule, '@self', `@/shop/{name}`)
                assert(not is_there)
                return (string.gsub(answer, name, 'name'))
            end
            assert(answer('key') == answer('box'))");
    }

    #[test]
    fn a_wrong_argument_is_an_error() {
        run("local compiled = luau.compile('return 1')
            for name, arguments in {
                parse = { {} }, parseExpr = { {} }, compile = { {} }, create = { {} },
            } do
                assert(not pcall(luau[name], table.unpack(arguments)), name)
                assert(not pcall(luau[name]), name)
            end
            assert(not pcall(luau.load, 'return 1', '=text'))
            assert(not pcall(luau.load, newproxy(true), '=text'))
            assert(not pcall(luau.load, compiled))
            assert(not pcall(luau.load, compiled, '=text', 5))
            assert(luau.load(compiled, '=text')() == 1)
            assert(compiled.bytecode and not compiled.text)
            local function first_column(place)
                return luau.create({ beginLine = 1, beginColumn = place, endLine = 1, endColumn = 1 }).beginColumn
            end
            for place, column in { [-1] = -1, [1.9] = 1, [2 ^ 31 - 1] = 2 ^ 31 - 1, ['1'] = 1 } do
                assert(first_column(place) == column, place)
            end
            for _, place in { 2 ^ 31, math.huge, 0 / 0 } do
                assert(not pcall(first_column, place), place)
            end");
    }

    /// Luau looks up a global like `math.abs` once, when it loads the source. Lute does nothing against that.
    #[test]
    fn what_was_loaded_keeps_the_library_of_then() {
        run(
            "local source = 'return function(number) return shop, math.abs(number) end'
            local ask = luau.load(luau.compile(source), '=text')()
            shop = 2
            math = { abs = function() return 'mine' end }
            local price, amount = ask(-3)
            assert(price == 2 and amount == 3)",
        );
    }

    /// A metamethod of the options can compile too, before they are read.
    #[test]
    fn options_can_have_metamethods() {
        run("local options = setmetatable({}, { __index = function(_, name)
                return if name == 'optimizationlevel' then luau.load(luau.compile('return 2'), '=text')() else nil
            end })
            assert(luau.load(luau.compile('return 1', options), '=text')() == 1)");
    }

    /// The `|` is in front of the last `?`, and what is behind an expression is missing.
    #[test]
    fn a_tree_has_even_the_oddities_of_lute() {
        run("local text = 'type Price = number?? | string'
            local types = luau.parse(text).root.statements[1].type.types
            assert(types[2].separator.location.beginColumn == string.find(text, '|', 1, true))
            assert(types[3].separator == nil)
            assert(#luau.parseExpr('1 -- pears').token.trailingTrivia == 0)
            assert(#luau.parse('const pears = 3').root.statements == 1)
            assert(#luau.parse('return 1 \\0 +').root.statements == 1)");
    }

    /// `tests/lute_reference.rs` of `neoc` compares the trees.
    #[test]
    fn a_text_in_double_brackets_as_a_type_is_misplaced_as_in_lute() {
        run("for _, source in {
                'type Pears = [[pears]]', 'type Pears = {[[pears]]}', 'type Pears = { [ [[pears]] ]: number }',
                'local function f(pears: [[pears]]): number end', 'return pears :: [[pears]]',
            } do
                assert(luau.parse(source).root, source)
            end
            luau.parseExpr('pears :: [[pears]]')");
        for source in [
            "type Pears = [[pears]] | [[plums]]",
            "type Pears = { [ [[pears]] ]: [[plums]] }",
        ] {
            run(&format!(
                "local is_parsed, problem = pcall(luau.parse, {source:?})
                assert(not is_parsed and string.find(problem, 'no shape', 1, true), problem)"
            ));
        }
    }

    #[test]
    fn a_source_has_its_locals_by_their_addresses() {
        run("local places, found = 0, nil
            local tree = luau.parse('local pears = 3')
            for key, value in tree do
                if type(key) == 'userdata' then places += 1 found = value end
            end
            assert(places == 1 and found == tree.root.statements[1].variables[1].node)");
    }

    #[test]
    fn deep_nesting_is_an_error_or_a_tree() {
        run("for _, count in { 900, 5000 } do
                for _, parts in { { '(', '1', ')' }, { '{', '', '}' }, { '- ', '1', '' }, { 'a.', 'b', '' } } do
                    local source = parts[1]:rep(count) .. parts[2] .. parts[3]:rep(count)
                    local is_parsed, result = pcall(luau.parseExpr, source)
                    assert(is_parsed or string.find(result, 'recursion', 1, true), result)
                end
            end");
    }

    /// Lute makes more than a million tables for the spaces of the first one.
    #[test]
    fn spaces_are_not_repeated_without_end() {
        run("local function source(count)
                return 'return {' .. ('\\r'):rep(count) .. '\\n' .. (\"'a',\\n\"):rep(count) .. '}'
            end
            local is_parsed, problem = pcall(luau.parse, source(1000))
            assert(not is_parsed and string.find(problem, 'repeats too much', 1, true), problem)
            assert(luau.parse(source(5)).root)
            assert(luau.parse((string.gsub(source(1000), '\\r', '\\r\\n'))).root)");
    }

    /// A chain in each of many groups is deeper than one of either alone, for which Luau has a limit.
    #[test]
    fn what_is_deeper_than_the_stack_is_an_error() {
        run("local function nested(open, close, count, links)
                return open:rep(count) .. '1' .. (('+a'):rep(links) .. close):rep(count)
            end
            local parts = {
                { '(', ')' }, { '{', '}' }, { 'a(', ')' }, { 'a[', ']' }, { '-(', ')' },
                { 'if a then ', ' else 1' }, { 'function() return ', ' end' },
            }
            for _, part in parts do
                for _, count in { 4, 200 } do
                    local source = nested(part[1], part[2], count, 2800 // count)
                    for _, run in { luau.parse, luau.compile } do
                        local is_done, result = pcall(run, 'return ' .. source)
                        assert(is_done or string.find(result, 'nested too deeply', 1, true), result)
                    end
                end
            end
            local source = nested('(', ')', 400, 500)
            for _, run in { luau.parseExpr, luau.parse, luau.compile } do
                local _, message = pcall(run, if run == luau.parseExpr then source else 'return ' .. source)
                assert(string.find(message, 'nested too deeply', 1, true), message)
            end");
    }

    /// Luau's parser and compiler have memory of their own, and can make much of a short source.
    #[test]
    fn a_source_cannot_take_all_memory() {
        const LIMIT: usize = 8 << 20;

        LEFT_FOR_TOOLS.set(LIMIT);
        let mut vm = Vm::new().unwrap();
        vm.add_require(Shop, &[LUAU], Everything).unwrap();
        vm.run(
            c"@/shop/main.luau",
            b"local luau = require('@test/luau')
            local copied = { 'local function f0(x) print(x) end' }
            for level = 1, 7 do
                copied[level + 1] = `local function f{level}(x) {string.rep(`f{level - 1}(x) `, 6)} end`
            end
            copied[9] = string.rep('f7(1) ', 10)
            local joined = { `local text = '{string.rep('a', 4000)}'` }
            for line = 1, 5000 do
                joined[line + 1] = `print(text .. '{line}')`
            end
            local sources = {
                [luau.compile] = { '--!optimize 2\\n' .. table.concat(copied, '\\n'), table.concat(joined, '\\n') },
                [luau.parse] = { string.rep('f()', 100000) },
                [luau.parseExpr] = { `\\{{string.rep('1,', 200000)}\\}` },
            }
            for run, sources in sources do
                for _, source in sources do
                    local is_done, problem = pcall(run, source)
                    assert(not is_done and problem == 'not enough memory', tostring(problem))
                    run('a()')
                end
            end",
        )
        .unwrap();
        // Whether it was done or refused, all is given back.
        assert_eq!(LEFT_FOR_TOOLS.get(), LIMIT);
    }

    /// One step after the other runs out of memory first, also the list of the blocks that count.
    #[test]
    fn a_tool_can_run_out_of_memory_anywhere() {
        let before = LEFT_FOR_TOOLS.get();
        let mut vm = Vm::new().unwrap();
        vm.add_require(Shop, &[LUAU], Everything).unwrap();
        for tool in ["parse", "compile"] {
            let source = format!(
                "local source = 'local a = {{ 1, b = f() }} -- why'
                local is_done, result = pcall(require('@test/luau').{tool}, source)
                assert(is_done, result)"
            );
            let mut limit = 0;
            loop {
                LEFT_FOR_TOOLS.set(limit);
                let result = vm.run(c"@/shop/main.luau", source.as_bytes());
                assert_eq!(LEFT_FOR_TOOLS.get(), limit);
                match result {
                    Ok(()) => break,
                    Err(problem) => assert!(problem.ends_with("not enough memory"), "{problem}"),
                }
                limit += 64;
            }
            assert!(limit > 1000, "{tool}: {limit}");
        }
        LEFT_FOR_TOOLS.set(before);
    }

    #[test]
    fn what_a_tool_takes_counts_for_the_limit_of_the_script() {
        let mut vm = Vm::new().unwrap();
        vm.add_require(Shop, &[LUAU], Everything).unwrap();
        vm.limit(memory_limit(16 << 20));
        for tool in ["parse", "compile"] {
            let script = |calls: usize| {
                format!(
                    "local luau = require('@test/luau')
                    pcall(luau.{tool}, string.rep('f()', {calls}))
                    print('goes on')"
                )
            };
            for (calls, result) in [
                (
                    1_000_000,
                    Err("the script needs more memory than its limit of 16 MiB"),
                ),
                (100, Ok(())),
            ] {
                let ran = vm.run(c"@/shop/main.luau", script(calls).as_bytes());
                match (ran, result) {
                    (Err(problem), Err(expected)) => {
                        assert!(problem.ends_with(expected), "{problem}")
                    }
                    (ran, expected) => assert_eq!(ran.is_ok(), expected.is_ok(), "{tool}: {ran:?}"),
                }
            }
        }
    }

    /// The list of a million lines grows from 4 to 8 MiB in one step, which is too much for both limits, and nothing before it for either.
    #[test]
    fn a_script_cannot_go_on_over_its_limit_when_little_is_left_for_the_tools() {
        const LIMIT: usize = 10 << 20;

        LEFT_FOR_TOOLS.set(LIMIT);
        let mut vm = Vm::new().unwrap();
        vm.add_require(Shop, &[LUAU], Everything).unwrap();
        vm.limit(memory_limit(LIMIT));
        let script = "local luau = require('@test/luau')
            pcall(luau.parse, string.rep('\\n', 1000000))
            print('goes on')";
        let problem = vm.run(c"@/shop/main.luau", script.as_bytes()).unwrap_err();
        assert!(problem.ends_with("its limit of 10 MiB"), "{problem}");
        assert_eq!(LEFT_FOR_TOOLS.get(), LIMIT);
    }

    #[test]
    fn source_without_lines_is_stopped_at_the_line_of_its_caller() {
        let mut vm = Vm::new().unwrap();
        vm.add_require(Shop, &[LUAU], Everything).unwrap();
        vm.register(c"wait", |state| {
            // SAFETY: a script with a time limit calls this.
            unsafe { state.end_time() };
            state.return_nothing()
        })
        .unwrap();
        vm.limit(time_limit(Duration::from_secs(60)));
        let script = "local luau = require('@test/luau')
            local source = 'return function() wait() while true do end end'
            luau.load(luau.compile(source, { debuglevel = 0 }), '=text')()()";
        let problem = vm.run(c"@/shop/main.luau", script.as_bytes()).unwrap_err();
        assert!(problem.starts_with("/shop/main.luau:3: "), "{problem}");
    }

    #[test]
    fn a_long_chain_of_shadowed_locals_is_a_tree() {
        run("local parameters = string.rep('a, ', 60000) .. 'a'
            local tree = luau.parse(`return function({parameters}) return a end`)
            local parameter = tree.root.statements[1].expressions[1].node.parameters[1].node
            assert(table.isfrozen(parameter))");
    }

    #[test]
    fn every_kind_of_line_end_works() {
        run("assert(#luau.parse('local x = 1\\rlocal y = 2').lineOffsets == 2)
            for _, source in { '-- a\\r\\nlocal x = 1', '\\rlocal x = 1\\n-- b', '\\r\\nlocal\\rx = 1\\r\\n', 'local x = 1\\r' } do
                assert(#luau.parse(source).root.statements == 1)
            end");
    }

    /// Lute 1.0.0 has the same.
    #[test]
    fn a_text_in_quotes_ends_where_lute_says() {
        run("local function ends(source)
                local place = luau.parseExpr(source).token.location
                return `{place.endLine}:{place.endColumn}`
            end
            assert(ends(\"'ab'\") == '1:3')
            assert(ends('[[a\\nb]]') == '1:4')");
    }

    #[test]
    fn a_tree_has_only_what_lute_has_in_it() {
        run(
            "local tree = luau.parse('local pears: number = 3; pears = pears')
            local names = {}
            -- The rest are addresses of locals.
            for name in tree do if type(name) == 'string' then table.insert(names, name) end end
            table.sort(names)
            assert(table.concat(names, ' ') == 'eof lineOffsets lines root')
            assert(table.isfrozen(tree.root.statements[1].variables[1].node))",
        );
    }
}
