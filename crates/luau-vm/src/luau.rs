//! What a script can do with Luau itself: parse, compile and load a source, find the file behind a `require`, and find out
//! the type of what a module returns.
//!
//! The functions are those that Lute 1.0.0 has in `@lute/luau`, with the same arguments and results. Some
//! sources are errors only here, and so is a module with too long a path. The top of `syntax.cpp` in the crate
//! `luau-sys` has the differences for sources.

use std::{cell::Cell, ffi::c_int};

use luau_sys::*;

use crate::{
    limits,
    require::{MODULE_FILES, resolve_module},
    vm::Offer,
};

thread_local! {
    /// How much more Luau's parser, compiler and type checker may take for the scripts of this thread, so that a source cannot
    /// fill the memory of the computer. It is enough for an ordinary source of 16 MB.
    static LEFT_FOR_TOOLS: Cell<usize> = const { Cell::new(1 << 30) };
}

/// Counts what they take, also for the [limit](crate::Limits::memory) of the script. With too little left, a script gets
/// the error "not enough memory".
const MEMORY_FOR_TOOLS: lute_NativeMemory = {
    unsafe extern "C" fn take(l: *mut lua_State, size: usize) -> bool {
        let Some(left) = LEFT_FOR_TOOLS.get().checked_sub(size) else {
            return false;
        };
        // SAFETY: only a tool that a script has called asks for it.
        let allowed = unsafe { limits::take(l, size) };
        if allowed {
            LEFT_FOR_TOOLS.set(left);
        }
        allowed
    }

    unsafe extern "C" fn give_back(l: *mut lua_State, size: usize) {
        // SAFETY: as above, and it is what `take` has counted.
        unsafe { limits::give_back(l, size) };
        LEFT_FOR_TOOLS.set(LEFT_FOR_TOOLS.get() + size);
    }

    lute_NativeMemory { take, give_back }
};

/// `parse`, `parse_expression`, `create_span`, `compile`, `load`, `resolve_module` and `type_of_module`, for a
/// [`Module`](crate::Module).
pub fn luau_functions() -> Vec<Offer> {
    // SAFETY: all of them are made for scripts to call, and check their arguments.
    unsafe {
        vec![
            Offer::from_c(c"parse", parse),
            Offer::from_c(c"parse_expression", parse_expression),
            Offer::from_c(c"create_span", lute_create_span),
            Offer::from_c(c"compile", compile),
            Offer::from_c(c"load", lute_load),
            Offer::from_c(c"resolve_module", resolve_module),
            Offer::from_c(c"type_of_module", type_of_module),
        ]
    }
}

unsafe extern "C-unwind" fn parse(l: *mut lua_State) -> c_int {
    // SAFETY: called by a script, whose arguments it checks.
    unsafe { lute_parse(l, MEMORY_FOR_TOOLS) }
}

unsafe extern "C-unwind" fn parse_expression(l: *mut lua_State) -> c_int {
    // SAFETY: called by a script, whose arguments it checks.
    unsafe { lute_parse_expression(l, MEMORY_FOR_TOOLS) }
}

unsafe extern "C-unwind" fn compile(l: *mut lua_State) -> c_int {
    // SAFETY: called by a script, whose arguments it checks.
    unsafe { lute_compile(l, MEMORY_FOR_TOOLS) }
}

unsafe extern "C-unwind" fn type_of_module(l: *mut lua_State) -> c_int {
    // SAFETY: called by a script. It checks the argument, and calls the functions as a script would.
    unsafe { lute_type_of_module(l, MODULE_FILES, MEMORY_FOR_TOOLS) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Files, Module, Permissions, Vm, tests::memory_limit};
    use std::{
        io,
        path::{Path, PathBuf},
        sync::LazyLock,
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

    /// `/shop/pears.luau` is not even valid, and still gets a type.
    #[test]
    fn a_module_has_a_type_only_if_it_is_there() {
        run("assert(luau.type_of_module('/shop/plums.luau') == nil)
            assert(luau.type_of_module('/shop/pears.luau').tag == 'typepack')
            assert(not pcall(luau.type_of_module, '/shop/pears.luau\\0'))");
    }

    /// A host with these files, of which those without a text cannot be read.
    struct Listed(&'static [(&'static str, Option<&'static str>)]);

    impl Files for Listed {
        fn locate(&self, name: &Path) -> Option<PathBuf> {
            Some(name.strip_prefix("shop/..").unwrap_or(name).into())
        }
        fn name(&self, file: &Path) -> PathBuf {
            file.into()
        }
        fn real_path(&self, file: &Path) -> Option<PathBuf> {
            let is_there = self.0.iter().any(|(path, _)| Path::new(path) == file);
            is_there.then(|| file.into())
        }
        fn is_directory(&self, path: &Path) -> bool {
            path == Path::new("/shop") || path == Path::new("/")
        }
        fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
            let mut files = self.0.iter();
            let found = files.find(|(path, _)| Path::new(path) == file);
            let text = found.and_then(|(_, text)| *text);
            Ok(text.ok_or(io::ErrorKind::PermissionDenied)?.into())
        }
        fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
            None
        }
    }

    fn tag_of_first_result(
        files: &'static [(&'static str, Option<&'static str>)],
        path: &str,
    ) -> String {
        let mut vm = Vm::new().unwrap();
        vm.add_require(Listed(files), &[LUAU], Permissions::everything())
            .unwrap();
        let source =
            format!("error(require('@test/luau').type_of_module('{path}').head[1].tag, 0)");
        let error = vm.run(c"@/shop/main.luau", source.as_bytes()).unwrap_err();
        error.to_string()
    }

    #[test]
    fn a_rust_module_is_not_mistaken_for_a_file() {
        let files = &[
            (
                "/shop/pears.luau",
                Some("--!strict\nreturn (require('@test/luau'))"),
            ),
            ("@test/luau", Some("--!strict\nreturn 3")),
        ];
        assert_eq!(tag_of_first_result(files, "/shop/pears.luau"), "any");
        assert_eq!(tag_of_first_result(files, "@test/luau"), "number");
    }

    #[test]
    fn configurations_count_for_what_is_in_their_folder() {
        const PEARS: Option<&str> = Some("local price = 3 return price");
        const STRICT: Option<&str> = Some("{ \"languageMode\": \"strict\" }");
        let strict = &[("/shop/pears.luau", PEARS), ("/.luaurc", STRICT)];
        assert_eq!(tag_of_first_result(strict, "/shop/pears.luau"), "number");
        // With two there, neither counts, even if one cannot be read.
        let two = &[
            ("/shop/pears.luau", PEARS),
            ("/shop/.luaurc", STRICT),
            ("/shop/.config.luau", None),
        ];
        assert_eq!(tag_of_first_result(two, "/shop/pears.luau"), "any");
        let beside = &[("pears.luau", PEARS), ("shop/.luaurc", STRICT)];
        assert_eq!(tag_of_first_result(beside, "shop/../pears.luau"), "any");
        let around = &[("pears.luau", PEARS), (".luaurc", STRICT)];
        assert_eq!(tag_of_first_result(around, "shop/../pears.luau"), "number");
    }

    /// As a host does that keeps the files of a script in a folder which the script does not know.
    struct InFolder(Listed);

    impl Files for InFolder {
        fn locate(&self, name: &Path) -> Option<PathBuf> {
            Some(Path::new("/shop").join(name))
        }
        fn name(&self, file: &Path) -> PathBuf {
            self.0.name(file)
        }
        fn real_path(&self, file: &Path) -> Option<PathBuf> {
            self.0.real_path(file)
        }
        fn is_directory(&self, path: &Path) -> bool {
            self.0.is_directory(path)
        }
        fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
            self.0.read(file)
        }
        fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
            self.0.alias(name, from)
        }
    }

    #[test]
    fn a_configuration_is_located_once() {
        let mut vm = Vm::new().unwrap();
        let files = InFolder(Listed(&[
            ("/shop/pears.luau", Some("local price = 3 return price")),
            ("/shop/.luaurc", Some("{ \"languageMode\": \"strict\" }")),
        ]));
        vm.add_require(files, &[LUAU], Permissions::everything())
            .unwrap();
        let source = b"local luau = require('@test/luau')
            assert(luau.type_of_module('pears.luau').head[1].tag == 'number')";
        vm.run(c"@main.luau", source).unwrap();
    }

    /// What it takes would otherwise come on top of what the calling VM can take.
    #[test]
    fn a_configuration_that_takes_too_much_is_left_out() {
        const PEARS: (&str, Option<&str>) =
            ("/shop/pears.luau", Some("local price = 3 return price"));
        const STRICT: (&str, Option<&str>) = ("/.luaurc", Some("{ \"languageMode\": \"strict\" }"));
        const fn around(configuration: &'static str) -> [(&'static str, Option<&'static str>); 3] {
            [PEARS, STRICT, ("/shop/.config.luau", Some(configuration))]
        }
        const TAKES_TOO_MUCH: [&[(&str, Option<&str>)]; 3] = [
            &around("while true do end"),
            &around("coroutine.wrap(function() while true do end end)()"),
            &around(
                "local pears = string.rep('x', 6e7)
                local more = pears .. pears
                return { luau = { languagemode = 'nocheck' } }",
            ),
        ];
        for files in TAKES_TOO_MUCH {
            assert_eq!(tag_of_first_result(files, "/shop/pears.luau"), "number");
        }
        const SMALL: [(&str, Option<&str>); 3] =
            around("return { luau = { languagemode = 'nocheck' } }");
        assert_eq!(tag_of_first_result(&SMALL, "/shop/pears.luau"), "any");
    }

    /// Luau's own formatting cuts a text off after 512 bytes.
    #[test]
    fn a_module_with_a_long_path_has_a_type() {
        struct Deep;

        impl Files for Deep {
            fn locate(&self, name: &Path) -> Option<PathBuf> {
                Some(name.into())
            }
            fn name(&self, file: &Path) -> PathBuf {
                file.into()
            }
            fn real_path(&self, file: &Path) -> Option<PathBuf> {
                let is_there = file.ends_with("main.luau") || file.ends_with("pears.luau");
                is_there.then(|| file.into())
            }
            fn is_directory(&self, path: &Path) -> bool {
                path == Path::new("/") || path.ends_with("folder")
            }
            fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
                let is_main = file.ends_with("main.luau");
                let source = if is_main {
                    "return require('./pears')"
                } else {
                    "return 3"
                };
                Ok(format!("--!strict\n{source}").into())
            }
            fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
                None
            }
        }

        let mut vm = Vm::new().unwrap();
        vm.add_require(Deep, &[LUAU], Permissions::everything())
            .unwrap();
        let source = b"local luau = require('@test/luau')
            local path = string.rep('/folder', 100) .. '/main.luau'
            assert(luau.type_of_module(path).head[1].tag == 'number')
            local ok, message = pcall(luau.type_of_module, string.rep('/folder', 5000) .. '/main.luau')
            assert(not ok and string.find(message, 'too long'), message)";
        vm.run(c"@/shop/main.luau", source).unwrap();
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
                resolve_module = { './pears' }, type_of_module = { {} },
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

    /// Also in a module that the one asked for only requires.
    #[test]
    fn a_module_that_is_deeper_than_the_stack_is_an_error() {
        static FILES: LazyLock<Vec<(&str, Option<&str>)>> = LazyLock::new(|| {
            static SOURCES: LazyLock<[String; 2]> = LazyLock::new(|| {
                [(200, 13), (400, 500)].map(|(count, links)| {
                    let ends = format!("{})", "+a".repeat(links)).repeat(count);
                    format!("--!strict\nlocal a = 1 return {}1{ends}", "(".repeat(count))
                })
            });
            let [deep, too_deep] = &*SOURCES;
            vec![
                ("/shop/deep.luau", Some(deep)),
                ("/shop/too_deep.luau", Some(too_deep)),
                ("/market/.config.luau", Some(too_deep)),
                ("/market/pears.luau", Some("--!strict\nreturn 3")),
                (
                    "/shop/main.luau",
                    Some("--!strict\nreturn require('./too_deep')"),
                ),
            ]
        });
        let mut vm = Vm::new().unwrap();
        vm.add_require(Listed(&FILES), &[LUAU], Permissions::everything())
            .unwrap();
        let source = b"local luau = require('@test/luau')
            -- The checker has a limit of its own, and then gives no type.
            local ok, message = pcall(luau.type_of_module, '/shop/deep.luau')
            assert(ok or string.find(message, 'ErrorType'), message)
            for _, path in { '/shop/too_deep.luau', '/shop/main.luau' } do
                local ok, message = pcall(luau.type_of_module, path)
                assert(not ok and string.find(message, 'nested too deeply'), tostring(message))
            end
            -- A configuration that cannot run is left out.
            assert(luau.type_of_module('/market/pears.luau').head[1].tag == 'number')";
        vm.run(c"@/shop/main.luau", source).unwrap();
    }

    /// The parser makes no tree then.
    #[test]
    fn a_module_that_the_parser_gives_up_on_can_be_asked_about() {
        static FILES: LazyLock<Vec<(&str, Option<&str>)>> = LazyLock::new(|| {
            static SOURCES: LazyLock<[String; 2]> =
                LazyLock::new(|| ["return ".to_owned() + &"(".repeat(2000), "= ".repeat(200)]);
            let [nested, wrong] = &*SOURCES;
            vec![
                ("/shop/nested.luau", Some(nested)),
                ("/shop/wrong.luau", Some(wrong)),
                (
                    "/shop/pears.luau",
                    Some("local a = require('./nested') return 3"),
                ),
            ]
        });
        let mut vm = Vm::new().unwrap();
        vm.add_require(Listed(&FILES), &[LUAU], Permissions::everything())
            .unwrap();
        let source = b"local luau = require('@test/luau')
            for _, name in { 'nested', 'wrong', 'pears' } do
                assert(luau.type_of_module(`/shop/{name}.luau`).tag == 'typepack')
            end";
        vm.run(c"@/shop/main.luau", source).unwrap();
    }

    /// Luau's parser, compiler and type checker have memory of their own, and can make much of a short source.
    #[test]
    fn a_source_cannot_take_all_memory() {
        const LIMIT: usize = 8 << 20;

        // The checker copies the table for each call of the function.
        static COPIES: LazyLock<String> = LazyLock::new(|| {
            let fields: String = (0..2000).map(|field| format!("a{field}: T,")).collect();
            let calls = "f(1) ".repeat(3000);
            format!("--!strict\nlocal f: <T>(T) -> {{ {fields} }} = nil :: any {calls} return f(1)")
        });
        static FILES: LazyLock<[(&str, Option<&str>); 2]> = LazyLock::new(|| {
            [
                ("/shop/copies.luau", Some(COPIES.as_str())),
                ("/shop/pears.luau", Some("--!strict\nreturn 3")),
            ]
        });

        LEFT_FOR_TOOLS.set(LIMIT);
        let mut vm = Vm::new().unwrap();
        vm.add_require(Listed(&*FILES), &[LUAU], Permissions::everything())
            .unwrap();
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
                [luau.type_of_module] = { '/shop/copies.luau' },
                [luau.parse_expression] = { `\\{{string.rep('1,', 200000)}\\}` },
            }
            for run, sources in sources do
                for _, source in sources do
                    local is_done, problem = pcall(run, source)
                    assert(not is_done and problem == 'not enough memory', tostring(problem))
                    run(if run == luau.type_of_module then '/shop/pears.luau' else 'a()')
                end
            end",
        )
        .unwrap();
        // Whether it was done or refused, all is given back.
        assert_eq!(LEFT_FOR_TOOLS.get(), LIMIT);
    }

    #[test]
    fn what_a_tool_takes_counts_for_the_limit_of_the_script() {
        let mut vm = Vm::new().unwrap();
        vm.add_require(Shop, &[LUAU], Permissions::everything())
            .unwrap();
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
