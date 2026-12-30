//! What a script can do with Luau itself: parse, compile and load a source, find the file behind a `require`, and
//! find out the types of what a module returns.
//!
//! The functions are those that Lute 1.0.0 has in `@lute/luau`, with the same arguments and results. Some
//! sources are errors only here. The top of `syntax.cpp` and `types.cpp` in the crate `luau-sys` has the differences.

use std::{cell::Cell, ffi::c_int};

use luau_sys::*;

use crate::{
    limits, loaded,
    require::{resolve_module, type_of_module},
    state::NativeFunction,
    vm::Offer,
};

thread_local! {
    /// How much more Luau's parser, compiler and type checker may take for the scripts of this thread, so that a source cannot fill the
    /// memory of the computer. It is enough for an ordinary source of 16 MB.
    static LEFT_FOR_TOOLS: Cell<usize> = const { Cell::new(1 << 30) };
}

/// Counts what Luau's parser, compiler and type checker take, also for the [limit](crate::Limits::memory) of the script. With too little left, a script gets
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

/// Lute's `parse`, `parseExpr`, `compile`, `load`, `resolveModule` and `typeofModule`, and the `create` of its `span`. For a [`Module`](crate::Module).
pub fn luau_functions() -> Vec<Offer> {
    // SAFETY: all of them are made for scripts to call, and check their arguments.
    unsafe {
        vec![
            Offer::without_integers(c"parse", PARSE),
            Offer::without_integers(c"parseExpr", PARSE_EXPR),
            Offer::without_integers(c"create", CREATE_SPAN),
            Offer::without_integers(c"compile", COMPILE),
            Offer::without_integers(c"load", LOAD),
            Offer::without_integers(c"resolveModule", RESOLVE_MODULE),
            Offer::without_integers(c"typeofModule", TYPEOF_MODULE),
        ]
    }
}

// These are also what native modules get under their names. Any script may call them.
pub(crate) const PARSE: NativeFunction = NativeFunction {
    call: parse,
    resume: None,
};
pub(crate) const PARSE_EXPR: NativeFunction = NativeFunction {
    call: parse_expression,
    resume: None,
};
pub(crate) const CREATE_SPAN: NativeFunction = NativeFunction {
    call: lute_create_span,
    resume: None,
};
pub(crate) const COMPILE: NativeFunction = NativeFunction {
    call: compile,
    resume: None,
};
pub(crate) const LOAD: NativeFunction = NativeFunction {
    call: load,
    resume: None,
};
pub(crate) const RESOLVE_MODULE: NativeFunction = NativeFunction {
    call: resolve_module,
    resume: None,
};
pub(crate) const TYPEOF_MODULE: NativeFunction = NativeFunction {
    call: typeof_module,
    resume: None,
};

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

unsafe extern "C-unwind" fn typeof_module(l: *mut lua_State) -> c_int {
    // SAFETY: called by a script, whose argument it checks.
    unsafe { type_of_module(l, COUNTER_FOR_TOOLS) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Everything, Files, Module, Permissions, Vm,
        tests::{memory_limit, time_limit},
    };
    use std::{
        io,
        path::{Path, PathBuf},
        sync::LazyLock,
        time::{Duration, Instant},
    };

    const LUAU: Module = Module {
        name: c"@test/luau",
        functions: luau_functions,
        methods_of: None,
        modules: Vec::new,
        refused: Vec::new,
    };

    /// `/shop/main.luau`, `/shop/pears.luau` and `/shop/key`. The second is no source that Luau could load. The home folder is `/shop` too.
    #[derive(Default)]
    struct Shop {
        has_bare_packages: bool,
    }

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
        fn has_bare_packages(&self) -> bool {
            self.has_bare_packages
        }
    }

    #[track_caller]
    fn run(source: &str) {
        let mut vm = Vm::new().unwrap();
        vm.add_require(Shop::default(), &[LUAU], Everything)
            .unwrap();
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

    #[test]
    fn a_bare_name_resolves_as_its_alias_for_a_host_with_bare_packages() {
        for has_bare_packages in [false, true] {
            let mut vm = Vm::new().unwrap();
            vm.add_require(Shop { has_bare_packages }, &[LUAU], Everything)
                .unwrap();
            let source = format!(
                "local luau = require('@test/luau')
                local from = '@/shop/main.luau'
                local no_prefix = 'require path must start with a valid prefix: ./, ../, or @'
                assert(luau.resolveModule('@home', from) == '/shop/pears.luau')
                local is_found, answer = pcall(luau.resolveModule, 'home', from)
                assert(is_found == {has_bare_packages}, answer)
                assert(answer == (if is_found then '/shop/pears.luau' else no_prefix), answer)
                for _, path in {{ 'home\\0', 5 }} do
                    local is_found, answer = pcall(luau.resolveModule, path, from)
                    assert(not is_found and answer == no_prefix, answer)
                end"
            );
            vm.run(c"@/shop/main.luau", source.as_bytes()).unwrap();
        }
    }

    /// The tree has the address of each local as a key, and these have the metatable that integers have.
    #[test]
    fn a_key_of_a_local_has_a_text_beside_integers() {
        let mut vm = Vm::new().unwrap();
        vm.add_require(Shop::default(), &[LUAU], Everything)
            .unwrap();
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

    type Sources = &'static [(&'static str, &'static str)];

    /// A host with these files, and with bare packages or without. A module that returns a number comes in on its stdin.
    struct Listed(Sources, bool);

    impl Files for Listed {
        fn locate(&self, name: &Path) -> Option<PathBuf> {
            Some(Path::new("/shop").join(name.strip_prefix(".").unwrap_or(name)))
        }
        fn name(&self, file: &Path) -> PathBuf {
            file.into()
        }
        fn real_path(&self, file: &Path) -> Option<PathBuf> {
            // As a system that takes `PEARS.luau` for `pears.luau`.
            let is_it = |path: &&str| file.as_os_str().eq_ignore_ascii_case(path);
            let found = self.0.iter().map(|(path, _)| *path).find(is_it);
            found.map(PathBuf::from)
        }
        fn is_directory(&self, path: &Path) -> bool {
            self.0.iter().any(|(file, _)| {
                let mut folders = Path::new(file).ancestors().skip(1);
                folders.any(|folder| folder == path)
            })
        }
        fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
            let mut files = self.0.iter();
            let found = files.find(|(path, _)| Path::new(path) == file);
            let (_, text) = found.ok_or(io::ErrorKind::NotFound)?;
            Ok((*text).into())
        }
        fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
            None
        }
        fn has_bare_packages(&self) -> bool {
            self.1
        }
        fn module_for_input(&self) -> Option<&'static str> {
            Some("input")
        }
        fn read_input(&self) -> io::Result<Vec<u8>> {
            Ok(b"--!strict\nreturn 3".into())
        }
    }

    fn run_with(files: Sources, source: &str) {
        run_listed(Listed(files, false), source);
    }

    fn run_listed(files: Listed, source: &str) {
        let mut vm = Vm::new().unwrap();
        vm.add_require(files, &[LUAU], Everything).unwrap();
        let source = format!(
            "local luau = require('@test/luau')
            local function type_of(path) return luau.typeofModule(path).head[1].tag end
            {source}"
        );
        vm.run(c"@/shop/main.luau", source.as_bytes()).unwrap();
    }

    #[test]
    fn a_module_has_a_type_only_if_it_is_there() {
        run_with(
            &[("/shop/pears.luau", "not even valid")],
            "assert(luau.typeofModule('/shop/plums.luau') == nil)
            assert(luau.typeofModule('/shop') == nil)
            assert(type(luau.typeofModule('/shop/PEARS.luau')) == 'table')
            assert(luau.typeofModule('/shop/pears.luau').tag == 'typepack')",
        );
    }

    /// Lute makes a copy of a type for each way that leads to it. For these nine types that is far more than 10 GB.
    #[test]
    fn types_that_contain_each_other_do_not_fill_the_memory() {
        static FRUIT: LazyLock<String> = LazyLock::new(|| {
            let mut fruit = String::from("--!strict\n");
            for own in 0..9 {
                let others = (0..9).filter(|&other| other != own);
                let fields: String = others
                    .map(|other| format!("f{other}: T{other}?, "))
                    .collect();
                fruit += &format!("type T{own} = {{ {fields} }}\n");
            }
            // The fields are written by their names.
            fruit + "type Price = { price: number }
                local first: T0, plain: Price, other: Price = {}, { price = 1 }, { price = 2 }
                return { a = first, b = other, c = setmetatable(plain, { __index = plain }), d = other }"
        });
        const SMALL: &str =
            "--!strict\nlocal plain = { price = 1 } return { b = plain, d = plain }";
        static FILES: LazyLock<[(&str, &str); 2]> =
            LazyLock::new(|| [("/shop/fruit.luau", &FRUIT), ("/shop/small.luau", SMALL)]);
        run_with(
            &*FILES,
            "local fruit = luau.typeofModule('/shop/fruit.luau').head[1].properties
            assert(gcinfo() < 200_000)
            assert(fruit.a.read.properties.f1.read)
            assert(fruit.b.read.properties.price and not fruit.b.read.metatable)
            assert(fruit.c.read.properties.price and fruit.c.read.metatable)
            assert(fruit.d.read == fruit.b.read)
            local small = luau.typeofModule('/shop/small.luau').head[1].properties
            assert(small.d.read.properties.price and small.d.read ~= small.b.read)",
        );
    }

    /// What a type has in it counts too: here a property of a table, which has a table of its own.
    #[test]
    fn a_wide_type_in_many_places_does_not_fill_the_memory() {
        const COUNT: usize = 1000;
        static WIDE: LazyLock<[String; 2]> = LazyLock::new(|| {
            let fields: String = (0..COUNT).map(|n| format!("f{n}: Wide?, ")).collect();
            let wide = format!("--!strict\ntype Wide = {{ {fields} }}\nlocal wide: Wide = {{}}\n");
            let copies = |text: &str| {
                let copies = (0..COUNT).map(|n| format!("m{n} = {text}, "));
                format!("{wide}return {{ {} }}", copies.collect::<String>())
            };
            [copies("wide"), copies("setmetatable(wide :: Wide, {})")]
        });
        static FILES: LazyLock<[(&str, &str); 2]> = LazyLock::new(|| {
            [
                ("/shop/plain.luau", &WIDE[0]),
                ("/shop/meta.luau", &WIDE[1]),
            ]
        });
        run_with(
            &*FILES,
            "local plain = luau.typeofModule('/shop/plain.luau').head[1].properties
            assert(plain.m999.read.properties.f999.read)
            assert(gcinfo() < 200_000, gcinfo())
            plain = nil
            local meta = luau.typeofModule('/shop/meta.luau').head[1].properties
            local last = meta.m999.read
            assert(last.metatable and last.properties.f999.read)
            assert(last.metatable ~= meta.m998.read.metatable)
            assert(gcinfo() < 400_000, gcinfo())",
        );
    }

    /// Each of these lines takes Luau's checker long.
    #[test]
    fn a_time_limit_ends_the_checker() {
        static MODULES: LazyLock<[String; 2]> = LazyLock::new(|| {
            let tables = (0..400).map(|n| format!("{{ a{n}: number, same: string }}"));
            let union = tables.collect::<Vec<_>>().join(" | ");
            let lines = "y = x\n".repeat(400);
            let slow = format!(
                "type A = {union}\ntype B = {union}
                local x: A, y: B = nil :: any, nil :: any\n{lines}return y"
            );
            [
                format!("--!strict\nlocal other = require('./second')\n{slow}"),
                format!("--!strict\n{slow}"),
            ]
        });
        static FILES: LazyLock<[(&str, &str); 2]> = LazyLock::new(|| {
            let [first, second] = &*MODULES;
            [("/shop/first.luau", first), ("/shop/second.luau", second)]
        });
        let mut vm = Vm::new().unwrap();
        vm.add_require(Listed(&*FILES, false), &[LUAU], Everything)
            .unwrap();
        vm.limit(time_limit(Duration::from_millis(500)));
        let start = Instant::now();
        let script = b"require('@test/luau').typeofModule('/shop/first.luau') while true do end";
        let problem = vm.run(c"@/shop/main.luau", script).unwrap_err();
        assert!(problem.ends_with("its limit of 500ms"), "{problem}");
        let taken = start.elapsed();
        assert!(taken < Duration::from_secs(10), "{taken:?}");
    }

    /// Lute takes files with such names for modules of its library.
    #[test]
    fn the_names_of_lutes_library_are_names_like_any_other() {
        const FILES: Sources = &[
            (
                "/shop/.luaurc",
                r#"{ "aliases": { "std": "./std", "lute": "./mine", "batteries": "./batteries" } }"#,
            ),
            (
                "/shop/std/pears.luau",
                "--!strict\nreturn require('./plums')",
            ),
            ("/shop/std/plums.luau", "--!strict\nreturn 3"),
            ("/shop/mine/pears.luau", "--!strict\nreturn 3"),
            ("/shop/batteries.luau", "--!strict\nreturn 3"),
            ("/shop/lute.luau", "--!strict\nreturn 3"),
            ("/shop/standard.luau", "--!strict\nreturn 3"),
            (
                "/shop/of_std.luau",
                "--!strict\nreturn require('@std/pears')",
            ),
            (
                "/shop/of_lute.luau",
                "--!strict\nreturn require('@lute/pears')",
            ),
            (
                "/shop/of_batteries.luau",
                "--!strict\nreturn require('@batteries')",
            ),
        ];
        run_with(
            FILES,
            "for _, path in {
                'std/pears.luau', 'batteries.luau', 'lute.luau', 'standard.luau',
                '/shop/of_std.luau', '/shop/of_lute.luau', '/shop/of_batteries.luau',
            } do
                assert(type_of(path) == 'number', path)
            end",
        );
    }

    /// Whoever may ask for types may not read stdin yet.
    #[test]
    fn the_types_of_the_input_need_its_own_permission() {
        struct Only(&'static [&'static str]);

        impl Permissions for Only {
            fn is_allowed(&self, module: &str, _: Option<&str>) -> bool {
                self.0.contains(&module)
            }
            fn ask(&self, module: &str, _: Option<&str>, _: &str) -> Result<(), String> {
                Err(format!("no {module}"))
            }
        }

        let run = |permissions| {
            let mut vm = Vm::new().unwrap();
            vm.add_require(Listed(&[], false), &[LUAU], permissions)
                .unwrap();
            let source = b"local types = require('@test/luau').typeofModule('-')
                assert(types.head[1].tag == 'number')";
            vm.run(c"@/shop/main.luau", source)
        };
        run(Only(&["@test/luau", "input"])).unwrap();
        let problem = run(Only(&["@test/luau"])).unwrap_err();
        assert!(problem.contains("no input"), "{problem}");
    }

    /// Packages `pears`, with a dependency of its own, and `r-e_d.2`.
    const PACKAGES: Sources = &[
        (
            "/shop/.luaurc",
            r#"{ "aliases": { "pears": "./packages/pears/src", "r-e_d.2": "./packages/pears/src" } }"#,
        ),
        (
            "/shop/packages/pears/.luaurc",
            r#"{ "aliases": { "seeds": "../seeds" } }"#,
        ),
        (
            "/shop/packages/pears/src/init.luau",
            "--!strict\nreturn require('seeds')",
        ),
        (
            "/shop/packages/pears/src/basket.luau",
            "--!strict\nreturn 3",
        ),
        ("/shop/packages/seeds.luau", "--!strict\nreturn 3"),
        ("/shop/plums.luau", "--!strict\nreturn 3"),
        ("/shop/bare.luau", "--!strict\nreturn require('pears')"),
        ("/shop/alias.luau", "--!strict\nreturn require('@pears')"),
        ("/shop/upper.luau", "--!strict\nreturn require('PEARS')"),
        ("/shop/marks.luau", "--!strict\nreturn require('R-E_D.2')"),
        ("/shop/missing.luau", "--!strict\nreturn require('figs')"),
        (
            "/shop/below.luau",
            "--!strict\nreturn require('pears/basket')",
        ),
        (
            "/shop/below_alias.luau",
            "--!strict\nreturn require('@pears/basket')",
        ),
        ("/shop/zero.luau", "--!strict\nreturn require('pears\\0')"),
        (
            "/shop/relative.luau",
            "--!strict\nreturn require('./plums')",
        ),
    ];

    #[test]
    fn types_come_by_bare_name_for_a_host_with_bare_packages() {
        run_listed(
            Listed(PACKAGES, true),
            "for _, name in { 'bare', 'alias', 'upper', 'marks', 'below_alias', 'relative' } do
                assert(type_of(`/shop/{name}.luau`) == 'number', name)
            end
            for _, name in { 'missing', 'below', 'zero' } do
                assert(type_of(`/shop/{name}.luau`) == 'any', name)
            end",
        );
    }

    /// Also for what a package requires itself.
    #[test]
    fn types_do_not_come_by_bare_name_without_bare_packages() {
        run_with(
            PACKAGES,
            "for _, name in { 'bare', 'upper', 'marks', 'alias' } do
                assert(type_of(`/shop/{name}.luau`) == 'any', name)
            end
            assert(type_of('/shop/below_alias.luau') == 'number')
            assert(type_of('/shop/relative.luau') == 'number')",
        );
    }

    #[test]
    fn types_come_by_bare_name_from_the_alias_of_a_configuration_in_luau() {
        const FILES: Sources = &[
            (
                "/shop/.config.luau",
                "return { luau = { aliases = { pears = './fruit' } } }",
            ),
            ("/shop/fruit.luau", "--!strict\nreturn 3"),
            ("/shop/bare.luau", "--!strict\nreturn require('pears')"),
        ];
        run_listed(
            Listed(FILES, true),
            "assert(type_of('/shop/bare.luau') == 'number')",
        );
    }

    /// Each name, and whether it is found without bare packages and with them. `pears` requires a bare name itself.
    const NAMES: [(&str, bool, bool); 11] = [
        ("pears", false, true),
        ("PEARS", false, true),
        ("r-e_d.2", false, true),
        ("@pears", false, true),
        ("@pears/basket", true, true),
        ("./plums", true, true),
        ("plums", false, false),
        ("figs", false, false),
        ("pears/basket", false, false),
        ("...", false, false),
        ("pears\\0", false, false),
    ];

    #[test]
    fn require_and_the_types_find_the_same_names() {
        /// The files of the packages, and for each name a module that requires it.
        static PROBES: LazyLock<Vec<(String, String)>> = LazyLock::new(|| {
            let probe = |(at, (name, ..)): (usize, &(&str, bool, bool))| {
                let source = format!("--!strict\nreturn require('{name}')");
                (format!("/shop/probe{at}.luau"), source)
            };
            NAMES.iter().enumerate().map(probe).collect()
        });
        static FILES: LazyLock<Vec<(&str, &str)>> = LazyLock::new(|| {
            let probes = PROBES.iter().map(|(path, source)| (&**path, &**source));
            PACKAGES.iter().copied().chain(probes).collect()
        });
        for has_bare_packages in [false, true] {
            for (at, (name, without, with)) in NAMES.into_iter().enumerate() {
                let is_found = if has_bare_packages { with } else { without };
                run_listed(
                    Listed(&FILES, has_bare_packages),
                    &format!(
                        "assert(pcall(require, '{name}') == {is_found}, 'require {name} {has_bare_packages}')
                        assert((type_of('/shop/probe{at}.luau') == 'number') == {is_found}, 'typeofModule')"
                    ),
                );
            }
        }
    }

    /// A relative path has only the folders around it that are in its text.
    #[test]
    fn configurations_count_for_what_is_in_their_folder() {
        const PEARS: &str = "local price = 3 return price";
        const STRICT: &str = "{ \"languageMode\": \"strict\" }";
        const FILES: Sources = &[
            ("/.luaurc", STRICT),
            ("/shop/pears.luau", PEARS),
            ("/shop/fruit/pears.luau", PEARS),
            ("/shop/fruit/.luaurc", STRICT),
            ("/shop/fruit/both/pears.luau", PEARS),
            (
                "/shop/fruit/both/.luaurc",
                "{ \"languageMode\": \"nocheck\" }",
            ),
            ("/shop/fruit/both/.config.luau", "error()"),
        ];
        run_with(
            FILES,
            "assert(type_of('/shop/pears.luau') == 'number')
            assert(type_of('pears.luau') == 'any')
            assert(type_of('fruit/pears.luau') == 'number')
            assert(type_of('fruit/both/pears.luau') == 'number')",
        );
    }

    /// What it takes would otherwise come on top of what the calling VM can take.
    #[test]
    fn a_configuration_that_takes_too_much_is_left_out() {
        const PEARS: &str = "local price = 3 return price";
        const FILES: Sources = &[
            ("/.luaurc", "{ \"languageMode\": \"strict\" }"),
            ("/endless/pears.luau", PEARS),
            ("/endless/.config.luau", "while true do end"),
            ("/coroutine/pears.luau", PEARS),
            (
                "/coroutine/.config.luau",
                "coroutine.wrap(function() while true do end end)()",
            ),
            ("/large/pears.luau", PEARS),
            (
                "/large/.config.luau",
                "local pears = string.rep('x', 6e7)
                local more = pears .. pears
                return { luau = { languagemode = 'nocheck' } }",
            ),
            ("/small/pears.luau", PEARS),
            (
                "/small/.config.luau",
                "return { luau = { languagemode = 'nocheck' } }",
            ),
        ];
        run_with(
            FILES,
            "for _, folder in { 'endless', 'coroutine', 'large' } do
                assert(type_of(`/{folder}/pears.luau`) == 'number', folder)
            end
            assert(type_of('/small/pears.luau') == 'any')",
        );
    }

    /// Also in a module that the one asked for only requires.
    #[test]
    fn a_module_that_is_deeper_than_the_stack_is_an_error() {
        static SOURCES: LazyLock<[String; 2]> = LazyLock::new(|| {
            [(200, 13), (400, 500)].map(|(count, links)| {
                let ends = format!("{})", "+a".repeat(links)).repeat(count);
                format!("--!strict\nlocal a = 1 return {}1{ends}", "(".repeat(count))
            })
        });
        static FILES: LazyLock<[(&str, &str); 5]> = LazyLock::new(|| {
            let [deep, too_deep] = &*SOURCES;
            [
                ("/shop/deep.luau", deep),
                ("/shop/too_deep.luau", too_deep),
                (
                    "/shop/requires.luau",
                    "--!strict\nreturn require('./too_deep')",
                ),
                ("/market/.config.luau", too_deep),
                ("/market/pears.luau", "--!strict\nreturn 3"),
            ]
        });
        run_with(
            &*FILES,
            "-- The checker has a limit of its own, and then gives no type.
            local ok, message = pcall(luau.typeofModule, '/shop/deep.luau')
            assert(ok or string.find(message, 'ErrorType'), message)
            for _, path in { '/shop/too_deep.luau', '/shop/requires.luau' } do
                local ok, message = pcall(luau.typeofModule, path)
                assert(not ok and string.find(message, 'nested too deeply'), tostring(message))
            end
            -- A configuration that cannot run is left out.
            assert(type_of('/market/pears.luau') == 'number')",
        );
    }

    #[test]
    fn a_configuration_that_is_deeper_than_the_stack_is_an_error_for_what_needs_it() {
        static DEEP: LazyLock<String> = LazyLock::new(|| {
            let ends = format!("{})", "+a".repeat(500)).repeat(400);
            format!("local a = 1 return {}1{ends}", "(".repeat(400))
        });
        static FILES: LazyLock<[(&str, &str); 2]> = LazyLock::new(|| {
            [
                ("/market/.config.luau", &DEEP),
                (
                    "/market/pears.luau",
                    "--!strict\nlocal a = require('@a/b') return 3",
                ),
            ]
        });
        run_with(
            &*FILES,
            "for _, find in {
                function() return luau.resolveModule('@a/b', '@/market/pears.luau') end,
                function() return luau.typeofModule('/market/pears.luau') end,
                function() return require('/market/pears') end,
            } do
                local ok, message = pcall(find)
                assert(not ok, tostring(message))
            end
            local _, message = pcall(luau.resolveModule, '@a/b', '@/market/pears.luau')
            assert(string.find(message, 'nested too deeply'), message)",
        );
    }

    /// Its many small constants would take far more memory than the VM of a configuration has.
    #[test]
    fn a_configuration_that_is_too_large_to_load_runs_nowhere() {
        static LARGE: LazyLock<String> = LazyLock::new(|| {
            let constants = (0..400_000).map(|n| format!("'{n}',"));
            let parts = constants.collect::<Vec<_>>();
            let functions = parts.chunks(1000).map(|part| {
                let part = part.concat();
                format!("function() return {{ {part} }} end,\n")
            });
            let functions = functions.collect::<String>();
            format!(
                "local more = {{ {functions} }}
                return {{ luau = {{ languagemode = 'nocheck', aliases = {{ a = '.' }} }} }}"
            )
        });
        static FILES: LazyLock<[(&str, &str); 3]> = LazyLock::new(|| {
            [
                ("/.luaurc", "{ \"languageMode\": \"strict\" }"),
                ("/market/.config.luau", &LARGE),
                ("/market/pears.luau", "local price = 3 return price"),
            ]
        });
        run_with(
            &*FILES,
            "assert(type_of('/market/pears.luau') == 'number')
            local ok, message = pcall(luau.resolveModule, '@a/pears', '@/market/pears.luau')
            assert(not ok and string.find(message, 'too large'), message)",
        );
    }

    #[test]
    fn a_configuration_that_the_script_has_no_memory_for_ends_it() {
        static LONG: LazyLock<String> = LazyLock::new(|| {
            let lines = "local pears = { 3 }\n".repeat(20_000);
            format!("do {lines} end return {{ luau = {{ aliases = {{ a = '.' }} }} }}")
        });
        static FILES: LazyLock<[(&str, &str); 2]> = LazyLock::new(|| {
            [
                ("/market/.config.luau", &LONG),
                (
                    "/market/pears.luau",
                    "--!strict\nreturn require('@a/plums')",
                ),
            ]
        });
        let mut vm = Vm::new().unwrap();
        vm.add_require(Listed(&*FILES, false), &[LUAU], Everything)
            .unwrap();
        vm.limit(memory_limit(6 << 20));
        let script = b"require('@test/luau').typeofModule('/market/pears.luau')";
        let problem = vm.run(c"@/shop/main.luau", script).unwrap_err();
        assert!(problem.ends_with("its limit of 6 MiB"), "{problem}");
    }

    /// As in Lute, for the types and for the aliases.
    #[test]
    fn a_configuration_can_start_with_a_line_for_unix() {
        const FILES: Sources = &[
            (
                "/shop/.config.luau",
                "#!/usr/bin/env lute\nreturn { luau = { languagemode = 'strict', aliases = { a = './fruit' } } }",
            ),
            ("/shop/pears.luau", "return require('@a/plums')"),
            ("/shop/fruit/plums.luau", "local price = 3 return price"),
            (
                "/shop/fruit/.luaurc",
                "#!/usr/bin/env lute\n{ \"languageMode\": \"strict\" }",
            ),
        ];
        run_with(FILES, "assert(type_of('/shop/pears.luau') == 'number')");
    }

    /// Luau finds all modules before it checks the first one, and each alias can run the configuration.
    #[test]
    fn a_time_limit_ends_the_search_for_modules() {
        const FILES: Sources = &[
            ("/shop/.config.luau", "while true do end"),
            (
                "/shop/pears.luau",
                "return { require('@a/a'), require('@b/b'), require('@c/c'), require('@d/d'), require('@e/e') }",
            ),
        ];
        let mut vm = Vm::new().unwrap();
        vm.add_require(Listed(FILES, false), &[LUAU], Everything)
            .unwrap();
        vm.limit(time_limit(Duration::from_millis(300)));
        let start = Instant::now();
        let script = b"require('@test/luau').typeofModule('/shop/pears.luau') while true do end";
        let problem = vm.run(c"@/market/main.luau", script).unwrap_err();
        assert!(problem.ends_with("its limit of 300ms"), "{problem}");
        let taken = start.elapsed();
        assert!(taken < Duration::from_millis(1900), "{taken:?}");
    }

    /// The parser makes no tree then.
    #[test]
    fn a_module_that_the_parser_gives_up_on_can_be_asked_about() {
        static SOURCES: LazyLock<[String; 2]> =
            LazyLock::new(|| ["return ".to_owned() + &"(".repeat(2000), "= ".repeat(200)]);
        static FILES: LazyLock<[(&str, &str); 3]> = LazyLock::new(|| {
            [
                ("/shop/nested.luau", &SOURCES[0]),
                ("/shop/wrong.luau", &SOURCES[1]),
                ("/shop/pears.luau", "local a = require('./nested') return 3"),
            ]
        });
        run_with(
            &*FILES,
            "for _, name in { 'nested', 'wrong', 'pears' } do
                assert(luau.typeofModule(`/shop/{name}.luau`).tag == 'typepack')
            end",
        );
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

        // The checker copies the table for each call of the function.
        static COPIES: LazyLock<String> = LazyLock::new(|| {
            let fields: String = (0..2000).map(|field| format!("a{field}: T,")).collect();
            let calls = "f(1) ".repeat(3000);
            format!("--!strict\nlocal f: <T>(T) -> {{ {fields} }} = nil :: any {calls} return f(1)")
        });
        static FILES: LazyLock<[(&str, &str); 2]> = LazyLock::new(|| {
            [
                ("/shop/copies.luau", &COPIES),
                ("/shop/pears.luau", "--!strict\nreturn 3"),
            ]
        });

        LEFT_FOR_TOOLS.set(LIMIT);
        let mut vm = Vm::new().unwrap();
        vm.add_require(Listed(&*FILES, false), &[LUAU], Everything)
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
                [luau.typeofModule] = { '/shop/copies.luau' },
                [luau.parseExpr] = { `\\{{string.rep('1,', 200000)}\\}` },
            }
            for run, sources in sources do
                for _, source in sources do
                    local is_done, problem = pcall(run, source)
                    assert(not is_done and problem == 'not enough memory', tostring(problem))
                    run(if run == luau.typeofModule then '/shop/pears.luau' else 'a()')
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
        vm.add_require(Shop::default(), &[LUAU], Everything)
            .unwrap();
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
        vm.add_require(Shop::default(), &[LUAU], Everything)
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

    /// The list of a million lines grows from 4 to 8 MiB in one step, which is too much for both limits, and nothing before it for either.
    #[test]
    fn a_script_cannot_go_on_over_its_limit_when_little_is_left_for_the_tools() {
        const LIMIT: usize = 10 << 20;

        LEFT_FOR_TOOLS.set(LIMIT);
        let mut vm = Vm::new().unwrap();
        vm.add_require(Shop::default(), &[LUAU], Everything)
            .unwrap();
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
        vm.add_require(Shop::default(), &[LUAU], Everything)
            .unwrap();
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
