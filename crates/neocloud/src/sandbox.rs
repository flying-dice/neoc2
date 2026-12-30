//! What the scripts of an app can load: its own files, the part of Lute's library that reaches nothing outside of the app, and `@sqlx` for its own database.

use std::{
    io,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use luau_vm::{
    Error, Files, Module, NativeLibrary, NativeModule, Offer, Permissions, TextError, Vm,
    handle_functions, hash_functions, request_functions, task_functions, time_functions,
    vm_functions,
};

use crate::{
    app::App,
    crypto, database,
    library::{Library, has_library_prefix, module},
    serving,
};

/// The linked packages that the apps get. The program selects them, and no app can.
#[derive(Clone, Copy)]
pub struct Packages {
    lute: bool,
    sqlx: bool,
}

impl Packages {
    /// What NeoCloud gives every app, also with `neocloud dev`.
    pub const DEPLOYED: Self = Self {
        lute: true,
        sqlx: true,
    };

    /// Gives the VM its `require`, for the files of this app and these packages.
    pub fn add_require(self, vm: &mut Vm, app: Arc<App>) -> Result<(), Error> {
        let modules = if self.lute { MODULES } else { &[] };
        let files = FilesOfApp {
            app,
            packages: self,
        };
        vm.add_require(files, modules, Allowed)
    }
}

/// Nothing else is there, so that a mistake in [`Allowed`] opens nothing.
const MODULES: &[Module] = &[
    Module {
        modules: || vec![crypto::MODULE, serving::MODULE, NET_CLIENT],
        ..module(c"@rust/lute", Vec::new)
    },
    module(c"@neoc/crypto", hash_functions),
    module(c"@neoc/handles", handle_functions),
    module(c"@neoc/requests", request_functions),
    module(c"@neoc/task", task_functions),
    module(c"@neoc/time", time_functions),
    module(c"@neoc/vm", vm_functions),
];

/// `@lute/net` has the client next to the server. So its functions are there, and each call is an error.
const NET_CLIENT: Module = module(c"net_client", || {
    let names = [c"connect", c"request"];
    names.map(|name| Offer::new(name, refuse_client)).into()
});

fn refuse_client() -> Result<(), TextError> {
    let problem = "NeoCloud does not let apps reach other servers";
    Err(TextError(problem.to_owned()))
}

/// These reach nothing but a clock, random bytes, the requests to the app and its own database.
const ALLOWED: [&str; 17] = [
    database::FOLDER,
    "@lute/crypto",
    "@lute/net",
    // Only there to say that it is refused.
    "@lute/net/client",
    "@lute/net/server",
    "@lute/task",
    "@lute/time",
    // With the limits that NeoCloud gives a VM, each call is an error.
    "@lute/vm",
    "@neoc/crypto",
    "@neoc/handles",
    "@neoc/requests",
    "@neoc/task",
    "@neoc/time",
    "@neoc/vm",
    "@rust/lute/crypto",
    "@rust/lute/net_client",
    "@rust/lute/net_server",
];

/// The same for every app.
struct Allowed;

impl Permissions for Allowed {
    fn is_allowed(&self, module: &str, _: Option<&str>) -> bool {
        ALLOWED.contains(&module)
    }

    fn ask(&self, module: &str, _: Option<&str>, _: &str) -> Result<(), String> {
        Err(format!("NeoCloud does not offer `{module}` to apps"))
    }
}

/// The files of an app, whose folder is `/`, and those of the selected packages, whose paths start with `@`.
struct FilesOfApp {
    app: Arc<App>,
    packages: Packages,
}

impl FilesOfApp {
    fn lute(&self) -> Library {
        Library {
            is_offered: self.packages.lute,
        }
    }

    /// Whether this is a path of `@sqlx`, and the apps get that. Every answer about `@sqlx` asks here.
    fn is_of_sqlx(&self, path: &Path) -> bool {
        self.packages.sqlx && path.starts_with(database::FOLDER)
    }

    fn sqlx_file(&self, path: &Path) -> Option<(String, &'static str)> {
        database::find(path).filter(|_| self.is_of_sqlx(path))
    }
}

/// The path from the folder of the app, for one that [`FilesOfApp::locate`] has made or that `require` has made of that.
fn path_in_app(path: &Path) -> Option<String> {
    let mut names = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => names.push(name.to_str()?),
            Component::RootDir | Component::CurDir => {}
            // `/..` is `/`, as for a system.
            Component::ParentDir => _ = names.pop(),
            Component::Prefix(_) => return None,
        }
    }
    Some(names.join("/"))
}

impl Files for FilesOfApp {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        if has_library_prefix(name) {
            return Some(name.to_owned());
        }
        if name.starts_with("~") {
            return None;
        }
        Some(Path::new("/").join(path_in_app(name)?))
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.to_owned()
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        if has_library_prefix(path) {
            let of_library = self.lute().find(path).map(|(file, _)| file.into());
            return of_library.or_else(|| Some(self.sqlx_file(path)?.0.into()));
        }
        let path = path_in_app(path)?;
        self.app.files.get(&path)?;
        Some(Path::new("/").join(path))
    }

    fn is_directory(&self, path: &Path) -> bool {
        if has_library_prefix(path) {
            let is_sqlx = self.is_of_sqlx(path) && path == Path::new(database::FOLDER);
            return self.lute().is_directory(path) || is_sqlx;
        }
        path_in_app(path).is_some_and(|path| self.app.files.is_directory(&path))
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        let content = if has_library_prefix(file) {
            let of_library = self.lute().find(file).map(|(_, source)| source);
            let source = of_library.or_else(|| Some(self.sqlx_file(file)?.1));
            source.map(str::as_bytes)
        } else {
            path_in_app(file).and_then(|path| self.app.files.get(&path))
        };
        Ok(content.ok_or(io::ErrorKind::NotFound)?.to_vec())
    }

    fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
        let is_native = self.is_of_sqlx(file) && database::is_native(file);
        Ok(is_native.then(|| NativeLibrary {
            path: file.to_owned(),
            module_to_allow: database::FOLDER.to_owned(),
            origin: file.display().to_string(),
        }))
    }

    /// Only for the one of [`Self::native_library`].
    fn load_native(&self, _library: &Path) -> Result<NativeModule, String> {
        // SAFETY: `neoc_module` has made it, and it is part of this program.
        unsafe { NativeModule::new(database::module()) }
    }

    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
        let folder = PathBuf::from(format!("@{name}"));
        let is_offered = self.lute().offers_alias(name, from) || self.is_of_sqlx(&folder);
        is_offered.then_some(folder)
    }

    fn module_to_allow(&self, file: &Path) -> Option<String> {
        self.lute().module_to_allow(file.to_str()?)
    }

    fn outermost_configuration_folder(&self, file: &Path) -> Option<PathBuf> {
        let mut folders = file.ancestors().skip(1);
        folders
            .find(|folder| neoc_packages::is_package(folder))
            .map(Path::to_owned)
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, collections::BTreeMap, rc::Rc};

    use neoc_module::NeocFunction;

    use crate::app::{AppFiles, Name};

    use super::*;

    const SELECTIONS: [Packages; 4] = [
        Packages {
            lute: false,
            sqlx: false,
        },
        Packages {
            lute: true,
            sqlx: false,
        },
        Packages {
            lute: false,
            sqlx: true,
        },
        Packages::DEPLOYED,
    ];

    fn app(files: &[(&str, &str)]) -> Arc<App> {
        let files = files.iter();
        let files = files.map(|&(path, content)| (path.to_owned(), content.as_bytes().to_vec()));
        Arc::new(App {
            name: Name::new("shop").unwrap(),
            files: AppFiles::from(files.collect::<BTreeMap<_, _>>()),
        })
    }

    /// Runs `script` as the `main.luau` of the app.
    fn run(packages: Packages, app: &Arc<App>, script: &str) -> Result<(), String> {
        let mut vm = Vm::new().unwrap();
        packages.add_require(&mut vm, app.clone()).unwrap();
        let result = vm.run(c"@./main.luau", script.as_bytes());
        result.map_err(|error| error.to_string())
    }

    /// The script runs if there is no `refusal`, and else fails with it.
    fn check(packages: Packages, app: &Arc<App>, script: &str, refusal: Option<&str>) {
        let result = run(packages, app, script);
        let is_as_expected = match (&result, refusal) {
            (Ok(()), None) => true,
            (Err(error), Some(reason)) => error.contains(reason),
            _ => false,
        };
        let Packages { lute, sqlx } = packages;
        assert!(
            is_as_expected,
            "lute {lute}, sqlx {sqlx}, {script}: {result:?}, not {refusal:?}"
        );
    }

    fn require(packages: Packages, app: &Arc<App>, name: &str, refusal: Option<&str>) {
        check(packages, app, &format!("require('{name}')"), refusal);
    }

    #[test]
    fn an_app_gets_the_selected_packages_alone() {
        let app = app(&[(
            ".luaurc",
            r#"{ "aliases": { "db": "@sqlx", "native": "@sqlx/native" } }"#,
        )]);
        for packages in SELECTIONS {
            let no_lute = (!packages.lute).then_some("@lute is not a valid alias");
            require(packages, &app, "@lute/time", no_lute);
            let no_sqlx = (!packages.sqlx).then_some("@sqlx is not a valid alias");
            for name in ["@sqlx", "@sqlx/native", "@db", "@db/native", "@native"] {
                require(packages, &app, name, no_sqlx);
            }
            for name in ["fs", "process"] {
                let refusal = if packages.lute {
                    format!("NeoCloud does not offer `@lute/{name}` to apps")
                } else {
                    "@lute is not a valid alias".to_owned()
                };
                require(packages, &app, &format!("@lute/{name}"), Some(&refusal));
            }
            if packages.lute {
                for client in [
                    "require('@lute/net').client",
                    "require('@rust/lute').net_client",
                ] {
                    let script = format!("{client}.request('http://127.0.0.1:1')");
                    let refusal = "NeoCloud does not let apps reach other servers";
                    check(packages, &app, &script, Some(refusal));
                }
            }
        }
    }

    /// They are not there, instead of there and broken: BUNDLE.md
    #[cfg(not(neocloud_bundle))]
    #[test]
    fn a_build_without_the_bundle_finds_none_of_its_modules() {
        let app = app(&[]);
        for (name, missing) in [
            ("@std/json", "json"),
            ("@std/net", "net"),
            ("@std/path/pathinterface", "pathinterface"),
            ("@std/path/posix/types", "types"),
            ("@std/path/types", "types"),
            ("@std/path/win32/types", "types"),
            ("@std/stringext", "stringext"),
            ("@std/tableext", "tableext"),
            ("@std/task", "task"),
            ("@std/test/assert", "assert"),
            ("@std/test/env", "env"),
            ("@std/test/failure", "failure"),
            ("@std/test/reporter", "reporter"),
            ("@std/test/types", "types"),
            ("@std/time", "time"),
            ("@std/time/duration", "time"),
        ] {
            let problem = format!("could not resolve child component \"{missing}\"");
            require(Packages::DEPLOYED, &app, name, Some(&problem));
        }
        // This folder is there, because of the runner in it that is refused.
        let problem = "no module present at resolved path";
        require(Packages::DEPLOYED, &app, "@std/test", Some(problem));
    }

    /// All of `@lute` and `@std`, by name.
    #[test]
    fn a_module_of_lute_loads_or_names_the_one_that_is_not_offered() {
        let app = app(&[]);
        for name in [
            "@lute/crypto",
            "@lute/net",
            "@lute/net/client",
            "@lute/net/server",
            "@lute/task",
            "@lute/time",
            "@lute/vm",
        ] {
            require(Packages::DEPLOYED, &app, name, None);
        }
        for name in [
            "@std/json",
            "@std/net",
            "@std/path/pathinterface",
            "@std/path/posix/types",
            "@std/path/types",
            "@std/path/win32/types",
            "@std/stringext",
            "@std/tableext",
            "@std/task",
            "@std/test",
            "@std/test/assert",
            "@std/test/env",
            "@std/test/failure",
            "@std/test/reporter",
            "@std/test/types",
            "@std/time",
            "@std/time/duration",
        ] {
            let result = run(Packages::DEPLOYED, &app, &format!("require('{name}')"));
            assert_eq!(result.is_ok(), cfg!(neocloud_bundle), "{name}: {result:?}");
        }
        for (name, refused) in [
            ("@lute/fs", "fs"),
            ("@lute/io", "io"),
            ("@lute/luau", "luau"),
            ("@lute/process", "process"),
            ("@lute/system", "system"),
            ("@std/fs", "fs"),
            ("@std/io", "io"),
            ("@std/luau", "luau"),
            ("@std/path", "system"),
            ("@std/path/posix", "process"),
            ("@std/path/win32", "process"),
            ("@std/process", "process"),
            ("@std/syntax", "luau"),
            ("@std/syntax/parser", "luau"),
            ("@std/syntax/printer", "luau"),
            ("@std/syntax/query", "luau"),
            ("@std/syntax/types", "luau"),
            ("@std/syntax/utils", "luau"),
            ("@std/syntax/utils/trivia", "luau"),
            ("@std/syntax/visitor", "luau"),
            ("@std/system", "system"),
            ("@std/system/platform", "system"),
            ("@std/test/runner", "process"),
        ] {
            let refusal = format!("NeoCloud does not offer `@lute/{refused}` to apps");
            require(Packages::DEPLOYED, &app, name, Some(&refusal));
        }
    }

    #[cfg(neocloud_bundle)]
    #[test]
    fn helpers_of_std_work_in_an_app() {
        let app = app(&[]);
        for script in [
            "local json = require('@std/json')
            local value = json.deserialize(json.serialize({ fruit = 'pears', counts = { 1, 2 } }))
            assert(value.fruit == 'pears' and value.counts[2] == 2)",
            "local time = require('@std/time')
            assert(time.duration.minutes(2):toSeconds() == 120)
            assert(time.since(time.now()) >= 0)",
            "local is_done = false
            require('@std/task').spawn(function() is_done = true end)
            assert(is_done)",
        ] {
            check(Packages::DEPLOYED, &app, script, None);
        }
        let script = "require('@std/net').request('http://127.0.0.1:1')";
        let refusal = "NeoCloud does not let apps reach other servers";
        check(Packages::DEPLOYED, &app, script, Some(refusal));
    }

    #[test]
    fn modules_of_lute_work_but_for_what_is_refused() {
        let app = app(&[]);
        let script = "local crypto = require('@lute/crypto')
            local digest = crypto.digest(crypto.hash.md5, 'pears')
            assert(buffer.len(digest) == 16 and buffer.readu8(digest, 0) == 0x20)
            local box = crypto.secretbox.seal('pears')
            assert(buffer.tostring(crypto.secretbox.open(box)) == 'pears')
            local other = { ciphertext = box.ciphertext, nonce = box.nonce, key = crypto.secretbox.keygen() }
            local ok, problem = pcall(function()
                crypto.secretbox.open(other)
            end)
            assert(not ok and problem == './main.luau:8: open: failed to verify the message', problem)";
        check(Packages::DEPLOYED, &app, script, None);
        for (call, refusal) in [
            (
                "require('@lute/net/client').websocket('ws://127.0.0.1:1')",
                "NeoCloud does not let apps reach other servers",
            ),
            (
                "require('@lute/crypto').password.hash('pears')",
                "NeoCloud does not offer the password functions",
            ),
            (
                "require('@lute/crypto').password.verify(buffer.create(1), 'pears')",
                "NeoCloud does not offer the password functions",
            ),
        ] {
            check(Packages::DEPLOYED, &app, call, Some(refusal));
        }
    }

    #[test]
    fn an_alias_of_the_app_replaces_no_selected_package() {
        let app = app(&[
            (
                ".luaurc",
                r#"{ "aliases": { "lute": "./mine", "sqlx": "./mine" } }"#,
            ),
            ("mine/time.luau", "return 'mine'"),
            ("mine/native.luau", "return 'mine'"),
        ]);
        for packages in SELECTIONS {
            for (name, is_selected) in [
                ("@lute/time", packages.lute),
                ("@sqlx/native", packages.sqlx),
            ] {
                let is_own = !is_selected;
                let script = format!("assert((require('{name}') == 'mine') == {is_own})");
                check(packages, &app, &script, None);
            }
        }
    }

    #[test]
    fn files_of_an_app_select_nothing() {
        let app = app(&[
            ("neoc.json", r#"{ "allow": ["@sqlx", "@lute/fs"] }"#),
            (".luaurc", r#"{ "aliases": { "other": "./@sqlx" } }"#),
            ("@sqlx/native.luau", "return 'mine'"),
            ("@lute/fs.luau", "return 'mine'"),
            ("native.luau", "return 'mine'"),
        ]);
        for packages in SELECTIONS {
            let script = "assert(require('./@sqlx/native') == 'mine')
                assert(require('@other/native') == 'mine')
                assert(require('./native') == 'mine')";
            check(packages, &app, script, None);
            let script = "assert(type(require('@sqlx/native')) == 'table')";
            let no_sqlx = (!packages.sqlx).then_some("@sqlx is not a valid alias");
            check(packages, &app, script, no_sqlx);
            let refusal = if packages.lute {
                "NeoCloud does not offer `@lute/fs` to apps"
            } else {
                "@lute is not a valid alias"
            };
            require(packages, &app, "@lute/fs", Some(refusal));
            let files = FilesOfApp {
                app: app.clone(),
                packages,
            };
            for (path, _) in app.files.iter() {
                let file = files.real_path(&Path::new("/").join(path)).unwrap();
                assert!(files.native_library(&file).unwrap().is_none(), "{path}");
            }
        }
    }

    #[test]
    fn an_app_cannot_load_what_the_packages_are_made_with() {
        let app = app(&[]);
        for packages in SELECTIONS {
            for name in [
                "@internal/arguments",
                "@internal/errors",
                "@internal/network",
                "@batteries/toml",
            ] {
                let alias = name.split('/').next().unwrap();
                let refusal = format!("{alias} is not a valid alias");
                require(packages, &app, name, Some(&refusal));
            }
            for name in [
                "@neoc/program",
                "@neoc/fs",
                "@neoc/stdio",
                "@neoc/luau",
                "@rust/lute/fs",
                "@rust/lute/environment",
            ] {
                let (alias, child) = name.rsplit_once('/').unwrap();
                let alias = alias.split('/').next().unwrap();
                let refusal = if packages.lute {
                    format!("could not resolve child component \"{child}\"")
                } else {
                    format!("{alias} is not a valid alias")
                };
                require(packages, &app, name, Some(&refusal));
            }
            if packages.lute {
                let script = "local lute = require('@rust/lute')
                    assert(lute.fs == nil and lute.environment == nil and lute.process == nil)";
                check(packages, &app, script, None);
            }
            // With these, a script could name itself as a file of a package.
            check(
                packages,
                &app,
                "assert(load == nil and loadstring == nil)",
                None,
            );
        }
    }

    #[test]
    fn a_package_of_an_app_gets_the_selected_packages_and_no_alias_of_the_app() {
        let package = "neoc_packages/github.com/example/pears@v1.0.0/init.luau";
        let app = app(&[
            (".luaurc", r#"{ "aliases": { "mine": "./mine" } }"#),
            ("mine.luau", "return 1"),
            (
                package,
                "local function get(name)
                    local is_there, problem = pcall(require, name)
                    return if is_there then 'there' else problem
                end
                return { mine = get('@mine'), lute = get('@lute/time'), sqlx = get('@sqlx') }",
            ),
        ]);
        for packages in SELECTIONS {
            let got = |is_selected, alias: &str| {
                if is_selected {
                    "there".to_owned()
                } else {
                    format!("{alias} is not a valid alias")
                }
            };
            let script = format!(
                "assert(require('@mine') == 1)
                local got = require('./{}')
                assert(string.find(got.mine, '@mine is not a valid alias', 1, true), got.mine)
                assert(string.find(got.lute, '{}', 1, true), got.lute)
                assert(string.find(got.sqlx, '{}', 1, true), got.sqlx)",
                package.strip_suffix("/init.luau").unwrap(),
                got(packages.lute, "@lute"),
                got(packages.sqlx, "@sqlx"),
            );
            check(packages, &app, &script, None);
        }
    }

    /// The files of an app, which count the native libraries that are loaded.
    struct CountsLoads {
        files: FilesOfApp,
        loads: Rc<Cell<u32>>,
        /// Gets this instead of the module of sqlx.
        instead: Option<fn() -> neoc_module::Module>,
    }

    impl Files for CountsLoads {
        fn locate(&self, name: &Path) -> Option<PathBuf> {
            self.files.locate(name)
        }

        fn name(&self, file: &Path) -> PathBuf {
            self.files.name(file)
        }

        fn real_path(&self, path: &Path) -> Option<PathBuf> {
            self.files.real_path(path)
        }

        fn is_directory(&self, path: &Path) -> bool {
            self.files.is_directory(path)
        }

        fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
            self.files.read(file)
        }

        fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
            self.files.native_library(file)
        }

        fn load_native(&self, library: &Path) -> Result<NativeModule, String> {
            self.loads.set(self.loads.get() + 1);
            let Some(instead) = self.instead else {
                return self.files.load_native(library);
            };
            // SAFETY: `neoc_module` makes it, and it is part of this program.
            unsafe { NativeModule::new(instead().into_library()) }
        }

        fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
            self.files.alias(name, from)
        }
    }

    /// [`Allowed`], or without `@sqlx`.
    struct MayHaveSqlx(bool);

    impl Permissions for MayHaveSqlx {
        fn is_allowed(&self, module: &str, origin: Option<&str>) -> bool {
            (self.0 || module != database::FOLDER) && Allowed.is_allowed(module, origin)
        }

        fn ask(&self, module: &str, _: Option<&str>, _: &str) -> Result<(), String> {
            Err(format!("no `{module}` here"))
        }
    }

    #[test]
    fn sqlx_is_loaded_only_once_it_is_allowed() {
        for (is_allowed, expected_loads) in [(false, 0), (true, 1)] {
            let loads = Rc::new(Cell::new(0));
            let files = CountsLoads {
                files: FilesOfApp {
                    app: app(&[]),
                    packages: Packages::DEPLOYED,
                },
                loads: loads.clone(),
                instead: None,
            };
            let mut vm = Vm::new().unwrap();
            vm.add_require(files, &[], MayHaveSqlx(is_allowed)).unwrap();
            let result = vm.run(c"@./main.luau", b"require('@sqlx/native')");
            let problem = result.map_err(|error| error.to_string()).err();
            let is_refused = problem
                .as_ref()
                .is_some_and(|problem| problem.contains("no `@sqlx` here"));
            assert_eq!(is_refused, !is_allowed, "{problem:?}");
            assert_eq!(loads.get(), expected_loads);
        }
    }

    fn wants(function: NeocFunction) -> neoc_module::Module {
        neoc_module::Module::new().from_neoc(function)
    }

    #[test]
    fn a_native_module_gets_nothing_of_neoc() {
        let modules: [(_, fn() -> neoc_module::Module); 6] = [
            ("share_input", || wants(NeocFunction::ShareInput)),
            ("parse", || wants(NeocFunction::Parse)),
            ("parse_expr", || wants(NeocFunction::ParseExpr)),
            ("create_span", || wants(NeocFunction::CreateSpan)),
            ("resume", || wants(NeocFunction::Resume)),
            ("defer_self", || wants(NeocFunction::DeferSelf)),
        ];
        for (name, module) in modules {
            let error = error_with(module);
            let refusal = format!("'{name}' is not offered by this program");
            assert!(error.contains(&refusal), "{error}");
        }
    }

    /// Of a script that gets this module instead of that of sqlx.
    fn error_with(module: fn() -> neoc_module::Module) -> String {
        let files = CountsLoads {
            files: FilesOfApp {
                app: app(&[]),
                packages: Packages::DEPLOYED,
            },
            loads: Rc::default(),
            instead: Some(module),
        };
        let mut vm = Vm::new().unwrap();
        vm.add_require(files, &[], Allowed).unwrap();
        let result = vm.run(c"@./main.luau", b"require('@sqlx/native')");
        result.unwrap_err().to_string()
    }
}
