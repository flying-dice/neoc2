//! What a script can do with Luau itself: parse, compile and load a source, and find the file behind a `require`.
//!
//! The functions are those that Lute 1.0.0 has in `@lute/luau`, with the same arguments and results. Some
//! sources are errors only here. The top of `syntax.cpp` in the crate `luau-sys` has the differences.

use std::ffi::c_int;

use luau_sys::*;

use crate::{require::resolve_module, vm::Offer};

/// `parse`, `parse_expression`, `create_span`, `compile`, `load` and `resolve_module`, for a
/// [`Module`](crate::Module).
pub fn luau_functions() -> Vec<Offer> {
    // SAFETY: all of them are made for scripts to call, and check their arguments.
    unsafe {
        vec![
            Offer::from_c(c"parse", lute_parse),
            Offer::from_c(c"parse_expression", lute_parse_expression),
            Offer::from_c(c"create_span", lute_create_span),
            Offer::from_c(c"compile", lute_compile),
            Offer::from_c(c"load", load),
            Offer::from_c(c"resolve_module", resolve_module),
        ]
    }
}

/// As every script that neoc loads, this one gets native code, if the VM has that.
unsafe extern "C-unwind" fn load(l: *mut lua_State) -> c_int {
    // SAFETY: called by a script. `lute_load` checks the arguments, and leaves the function on top.
    unsafe {
        lute_load(l);
        luau_codegen_compile(l, -1);
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Files, Module, Permissions, Vm};
    use luau_sys::lua_newstate;
    use std::{
        cell::Cell,
        ffi::c_void,
        io,
        path::{Path, PathBuf},
        ptr,
    };

    const LUAU: Module = Module {
        name: c"@test/luau",
        functions: luau_functions,
        methods_of: None,
        modules: Vec::new,
        refused: Vec::new,
    };

    /// `/shop/main.luau`, `/shop/pears.luau` and `/shop/key`. The second is no source that Luau could load.
    struct Shop;

    impl Files for Shop {
        fn locate(&self, name: &Path) -> Option<PathBuf> {
            Some(name.into())
        }
        fn name(&self, file: &Path) -> PathBuf {
            file.into()
        }
        fn real_path(&self, file: &Path) -> Option<PathBuf> {
            let is_there = ["/shop/main.luau", "/shop/pears.luau", "/shop/key"]
                .map(Path::new)
                .contains(&file);
            is_there.then(|| file.into())
        }
        fn is_directory(&self, path: &Path) -> bool {
            path == Path::new("/shop") || path == Path::new("/")
        }
        fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
            Ok(b"this is no Luau".into())
        }
        fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
            None
        }
    }

    #[track_caller]
    fn run(source: &str) {
        let mut vm = Vm::new().unwrap();
        vm.add_require(Shop, &[LUAU], Permissions::everything())
            .unwrap();
        let source = format!("local luau = require('@test/luau') {source}");
        vm.run(c"@/shop/main.luau", source.as_bytes()).unwrap();
    }

    #[test]
    fn a_module_resolves_to_its_path_and_is_not_loaded() {
        run("local from = '@/shop/main.luau'
            for _ = 1, 2 do
                assert(luau.resolve_module('./pears', from) == '/shop/pears.luau')
                assert(luau.resolve_module('@self', from) == '/shop/main.luau')
                assert(luau.resolve_module('@test/luau', from) == '@test/luau')
            end
            assert(not pcall(luau.resolve_module, './plums', from))
            assert(not pcall(luau.resolve_module, './pears', '=from no file'))
            assert(not pcall(luau.resolve_module, './pears', from .. '\\0.luau'))
            assert(not pcall(require, './pears'))
            assert(require('@test/luau') == luau)");
    }

    /// Scripts can ask for any path, so they must not learn which files are there.
    #[test]
    fn a_file_that_is_no_module_resolves_as_a_missing_one() {
        run("local function answer(name)
                local is_there, answer = pcall(luau.resolve_module, '@self', `@/shop/{name}`)
                assert(not is_there)
                return (string.gsub(answer, name, 'name'))
            end
            assert(answer('key') == answer('box'))");
    }

    #[test]
    fn a_wrong_argument_is_an_error() {
        run("local compiled = luau.compile('return 1')
            for name, arguments in {
                parse = { {} }, parse_expression = { {} }, compile = { {} }, create_span = { {} },
                resolve_module = { './pears' },
            } do
                assert(not pcall(luau[name], table.unpack(arguments)), name)
                assert(not pcall(luau[name]), name)
            end
            assert(not pcall(luau.load, 'return 1', '=text'))
            assert(not pcall(luau.load, newproxy(true), '=text'))
            assert(not pcall(luau.load, compiled))
            assert(not pcall(luau.load, compiled, '=text', 5))
            assert(not pcall(luau.load, compiled, '=te\\0xt'))
            assert(luau.load(compiled, '=text')() == 1)
            assert(compiled.bytecode and not compiled['bytecode\\0'])
            for _, take in { luau.parse, luau.parse_expression, luau.compile } do
                assert(not pcall(take, '1 \\0 + 2') and not pcall(take, 'return 1 \\0 return 2'))
            end
            local far = { beginLine = 1, beginColumn = 1, endLine = 1, endColumn = 2 ^ 32 - 1 }
            assert(luau.create_span(far).endColumn == 2 ^ 32 - 1)
            for _, place in { -1, 0.5, math.huge, 0 / 0, '1' } do
                local span = { beginLine = 1, beginColumn = place, endLine = 1, endColumn = 1 }
                assert(not pcall(luau.create_span, span), place)
            end");
    }

    /// Luau looks up a global like `math.abs` once, unless it knows that something can replace it.
    #[test]
    fn what_was_loaded_sees_that_a_global_is_replaced() {
        run("shop = { price = 1 }
            local source = 'return function(number) return shop.price, math.abs(number) end'
            local ask = luau.load(luau.compile(source, { optimizationlevel = 2 }), '=text')()
            shop = { price = 2 }
            math = { abs = function() return 'mine' end }
            local price, amount = ask(-3)
            assert(price == 2 and amount == 'mine')");
    }

    /// A metamethod of the options can compile too, before they are read.
    #[test]
    fn options_can_have_metamethods() {
        run("local options = setmetatable({}, { __index = function(_, name)
                return if name == 'optimizationlevel' then luau.load(luau.compile('return 2'), '=text')() else nil
            end })
            assert(luau.load(luau.compile('return 1', options), '=text')() == 1)");
    }

    /// Lute 1.0.0 puts the `|` in front of the last `?`, and leaves the comment out.
    #[test]
    fn a_tree_has_all_of_the_source_in_order() {
        run("local text = 'type Price = number?? | string'
            local types = luau.parse(text).root.statements[1].type.types
            assert(types[2].separator == nil)
            assert(types[3].separator.location.beginColumn == string.find(text, '|', 1, true))
            local trivia = luau.parse_expression('1 -- pears\\n -- plums').token.trailingTrivia
            assert(#trivia == 5 and trivia[5].text == '-- plums')
            assert(not pcall(luau.parse_expression, '1 --[[ pears'))");
    }

    /// Whatever Lute has no shape for must not get lost.
    #[test]
    fn what_has_no_shape_is_an_error() {
        for source in [
            "const pears = 3",
            "local function pears() end const function plums() end",
            "do const pears = 3 end",
            "type Pears = [[pears]]",
            "type Pears = { [ [[pears]] ]: number }",
        ] {
            run(&format!(
                "local is_parsed, problem = pcall(luau.parse, {source:?})
                assert(not is_parsed and string.find(problem, 'no shape', 1, true), problem)"
            ));
        }
    }

    #[test]
    fn deep_nesting_is_an_error_or_a_tree() {
        run("for _, count in { 900, 5000 } do
                for _, parts in { { '(', '1', ')' }, { '{', '', '}' }, { '- ', '1', '' }, { 'a.', 'b', '' } } do
                    local source = parts[1]:rep(count) .. parts[2] .. parts[3]:rep(count)
                    local is_parsed, result = pcall(luau.parse_expression, source)
                    assert(is_parsed or string.find(result, 'recursion', 1, true), result)
                end
            end");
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
            for _, run in { luau.parse_expression, luau.parse, luau.compile } do
                local _, message = pcall(run, if run == luau.parse_expression then source else 'return ' .. source)
                assert(string.find(message, 'nested too deeply', 1, true), message)
            end");
    }

    /// Luau's parser and compiler have memory of their own, and can make much of a short source.
    #[test]
    fn what_a_source_takes_counts_for_the_memory_of_the_vm() {
        let mut vm = vm_within_limit();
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
                [luau.parse_expression] = { `\\{{string.rep('1,', 200000)}\\}` },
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
        drop(vm);
        assert_eq!(USED.get(), 0);
    }

    /// What is taken for the compiler in advance must not be missing for its result.
    #[test]
    fn increasing_the_memory_limit_preserves_successful_compilation() {
        const STEP: usize = 4096;

        let compiles_with = |left: usize| {
            LIMIT.set(usize::MAX);
            let mut vm = vm_within_limit();
            vm.offer(c"leave", |left: u32| LIMIT.set(USED.get() + left as usize))
                .unwrap();
            let source = format!(
                "local luau = require('@test/luau')
                local source = `return '{{string.rep('a', 40000)}}'`
                leave({left})
                luau.compile(source)",
            );
            vm.run(c"@/shop/main.luau", source.as_bytes()).is_ok()
        };
        let enough = (0..300)
            .map(|steps| steps * STEP)
            .find(|&left| compiles_with(left));
        let enough = enough.unwrap();
        assert!(enough > 40_000);
        // Over several of the parts that native memory is reserved in, so that each part gets close to the limit once.
        for more in (0..50).map(|steps| steps * STEP) {
            assert!(compiles_with(enough + more), "{enough} and {more}");
        }
    }

    fn vm_within_limit() -> Vm {
        // SAFETY: the allocator does what Luau asks of one, and nobody else has the new state.
        let mut vm =
            unsafe { Vm::open(lua_newstate(Some(allocate_within_limit), ptr::null_mut())) }
                .unwrap();
        vm.add_require(Shop, &[LUAU], Permissions::everything())
            .unwrap();
        vm
    }

    thread_local! {
        static LIMIT: Cell<usize> = const { Cell::new(8 << 20) };
        static USED: Cell<usize> = const { Cell::new(0) };
    }

    unsafe extern "C-unwind" fn allocate_within_limit(
        data: *mut c_void,
        memory: *mut c_void,
        old_size: usize,
        new_size: usize,
    ) -> *mut c_void {
        let used = USED.get() - old_size + new_size;
        if new_size > old_size && used > LIMIT.get() {
            return ptr::null_mut();
        }
        USED.set(used);
        // SAFETY: as Luau asked.
        unsafe { crate::tests::allocate(data, memory, old_size, new_size) }
    }

    #[test]
    fn a_long_chain_of_shadowed_locals_is_a_tree() {
        run("local parameters = string.rep('a, ', 60000) .. 'a'
            local tree = luau.parse(`return function({parameters}) return a end`)
            local parameter = tree.root.statements[1].expressions[1].node.parameters[1].node
            assert(table.isfrozen(parameter))");
    }

    #[test]
    fn only_a_line_feed_ends_a_line() {
        run("for _, source in { '-- a\\r\\nlocal x = 1', '\\rlocal x = 1\\n-- b', '\\r\\nlocal\\rx = 1\\r\\n', 'local x = 1\\r' } do
                assert(#luau.parse(source).root.statements == 1)
            end");
    }

    /// Lute 1.0.0 has the same.
    #[test]
    fn a_text_in_quotes_ends_where_lute_says() {
        run("local function ends(source)
                local place = luau.parse_expression(source).token.location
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
            for name in tree do table.insert(names, name) end
            table.sort(names)
            assert(table.concat(names, ' ') == 'eof lineOffsets lines root')
            assert(table.isfrozen(tree.root.statements[1].variables[1].node))",
        );
    }
}
