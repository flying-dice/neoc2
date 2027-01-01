//! What the scripts of an app with a manifest can load: its own files, the modules under `@neocloud` that the manifest names, and the registry if its
//! `resource_allowlist` has that. Nothing of Lute, of Rust's library or of sqlx is here.
//!
//! Those modules are Luau files in this program, on functions of the VM and of this crate. Only files whose path starts with `@` get these functions. An app has no
//! such file, and cannot name a script itself: it has neither `load` nor a way to choose a path outside of `/`.

use std::{
    ffi::CStr,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use luau_vm::{
    Error, Files, Module, Permissions, Vm, garbage_functions, handle_functions, request_functions,
    task_functions,
};

use crate::{
    app::App,
    json, kv,
    library::{has_library_prefix, module},
    manifest,
    sandbox::path_in_app,
    serving, settings, sql, web_helpers,
};

/// Runs the app.
pub const MAIN: &[u8] = include_bytes!("../luau/platform/main.luau");
pub const MAIN_NAME: &CStr = c"@@neocloud-platform/main.luau";

const FILES: [(&str, &str); 14] = [
    (
        "@kv/apps/registry.luau",
        include_str!("../luau/neocloud/registry.luau"),
    ),
    (
        "@neocloud/env.luau",
        include_str!("../luau/neocloud/env.luau"),
    ),
    (
        "@neocloud/http.luau",
        include_str!("../luau/neocloud/http.luau"),
    ),
    (
        "@neocloud/json.luau",
        include_str!("../luau/neocloud/json.luau"),
    ),
    (
        "@neocloud/kv.luau",
        include_str!("../luau/neocloud/kv.luau"),
    ),
    (
        "@neocloud/log.luau",
        include_str!("../luau/neocloud/log.luau"),
    ),
    (
        "@neocloud/sql.luau",
        include_str!("../luau/neocloud/sql.luau"),
    ),
    (
        "@neocloud/unicode.luau",
        include_str!("../luau/neocloud/unicode.luau"),
    ),
    (
        "@neocloud/url.luau",
        include_str!("../luau/neocloud/url.luau"),
    ),
    (
        "@neocloud/uuid.luau",
        include_str!("../luau/neocloud/uuid.luau"),
    ),
    (
        "@neocloud-platform/http.luau",
        include_str!("../luau/platform/http.luau"),
    ),
    (
        "@neocloud-platform/json.luau",
        include_str!("../luau/platform/json.luau"),
    ),
    (
        "@neocloud-platform/registry.luau",
        include_str!("../luau/platform/registry.luau"),
    ),
    (
        "@neocloud-platform/sql.luau",
        include_str!("../luau/platform/sql.luau"),
    ),
];

/// The aliases that are never the app's own, whatever its `.luaurc` says. Of all that could be behind them, it gets only what its manifest names.
const RESERVED: [&str; 7] = ["neocloud", "kv", "neoc", "lute", "std", "sqlx", "rust"];

/// The one of [`RESERVED`] for resources. Each is behind the name of its owner: `kv://apps/registry` is `@kv/apps/registry`.
const RESOURCES: &str = "kv";
/// What [`manifest::REGISTRY`] is as a module.
const REGISTRY_MODULE: &str = "@kv/apps/registry";

/// The files of [`FILES`] that no app can load.
const PRIVATE: &str = "neocloud-platform";

/// Leads [`MAIN`] to the file of the app that runs first.
const ENTRY: &str = "neocloud-entry";
const ENTRY_FILE: &str = "@neocloud-entry.luau";

/// In front of the name of each of [`MODULES`].
const HOST: &str = "@neocloud-host/";

const MODULES: &[Module] = &[
    serving::PLATFORM_MODULE,
    json::MODULE,
    kv::MODULE,
    settings::ENV,
    settings::LOG,
    sql::MODULE,
    web_helpers::UNICODE,
    web_helpers::URL,
    web_helpers::UUID,
    module(c"@neocloud-host/garbage", garbage_functions),
    module(c"@neocloud-host/handles", handle_functions),
    module(c"@neocloud-host/requests", request_functions),
    module(c"@neocloud-host/task", task_functions),
];

/// In place of Luau's `print`, for an app whose messages nobody may see.
fn print_nothing() {}

/// Gives the VM its `require`, for [`MAIN`] and this app, which has a manifest.
pub fn add_require(vm: &mut Vm, app: Arc<App>) -> Result<(), Error> {
    if app.hides_messages() {
        // Before any script runs, so that none can keep the other one.
        vm.offer(c"print", print_nothing)?;
    }
    vm.add_require(FilesOfPlatform(app.clone()), MODULES, Granted(app))
}

struct Granted(Arc<App>);

impl Permissions for Granted {
    fn is_allowed(&self, module: &str, _: Option<&str>) -> bool {
        // No app gets as far as this with one of these: see `offers_rust`.
        let is_of_host = module.starts_with(HOST);
        let manifest = self.0.manifest.as_ref();
        is_of_host
            || manifest.is_some_and(|manifest| {
                if module == REGISTRY_MODULE {
                    manifest.grants_registry(&self.0.name)
                } else {
                    manifest.grants(module)
                }
            })
    }

    fn ask(&self, module: &str, _: Option<&str>, _: &str) -> Result<(), String> {
        let manifest = self.0.manifest.as_ref();
        Err(if module == REGISTRY_MODULE {
            // Only the owner can have it in the one and lack the other.
            let is_listed = manifest.is_some_and(|manifest| manifest.uses_registry);
            let field = if is_listed {
                "resources"
            } else {
                "resource_allowlist"
            };
            let uri = manifest::REGISTRY;
            format!("`{uri}` is not in the `{field}` of `{}`", manifest::FILE)
        } else if manifest::is_offered(module) {
            format!("`{module}` is not in the `apis` of `{}`", manifest::FILE)
        } else {
            format!("NeoCloud does not offer `{module}` to this app")
        })
    }
}

/// The files of the app, whose folder is `/`, and those of the platform, whose paths start with `@`.
struct FilesOfPlatform(Arc<App>);

/// The alias that this path of the platform is behind.
fn alias_of(path: &Path) -> Option<&str> {
    path.iter().next()?.to_str()?.strip_prefix('@')
}

fn is_reserved(path: &Path) -> bool {
    alias_of(path).is_some_and(|alias| RESERVED.contains(&alias))
}

/// How many names the folders of a reserved alias have. A module has one more.
fn depth_of_folders(path: &Path) -> usize {
    if alias_of(path) == Some(RESOURCES) {
        2
    } else {
        1
    }
}

fn find(path: &Path) -> Option<&'static str> {
    let mut files = FILES.into_iter();
    let (_, source) = files.find(|(file, _)| Path::new(file) == path)?;
    Some(source)
}

impl FilesOfPlatform {
    /// The file that runs first as a module, which returns it as a function. `require` lets no module wait, and this function can. Its lines and its
    /// name are those of the file.
    fn entry(&self) -> Option<Vec<u8>> {
        let source = self.0.files.get(self.0.entry())?;
        Some([b"return function(...) ", source, b"\nend"].concat())
    }
}

impl Files for FilesOfPlatform {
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
        if file == Path::new(ENTRY_FILE) {
            return Path::new(".").join(self.0.entry());
        }
        file.to_owned()
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        if has_library_prefix(path) {
            // Whatever an app looks for behind a reserved alias is there, so that it hears that it cannot have it.
            let is_module = path
                .extension()
                .is_some_and(|extension| extension == "luau")
                && path
                    .file_stem()
                    .is_some_and(|name| !name.as_encoded_bytes().starts_with(b"."));
            // Not beside a folder with the same name, or the way through that would not be clear.
            let is_in_folder = path.iter().count() > depth_of_folders(path);
            let is_refused = is_module && is_reserved(path) && is_in_folder;
            let is_there = is_refused || find(path).is_some() || path == Path::new(ENTRY_FILE);
            return is_there.then(|| path.to_owned());
        }
        let path = path_in_app(path)?;
        self.0.files.get(&path)?;
        Some(Path::new("/").join(path))
    }

    fn is_directory(&self, path: &Path) -> bool {
        if has_library_prefix(path) {
            let is_folder = (1..=depth_of_folders(path)).contains(&path.iter().count());
            return is_folder && (is_reserved(path) || alias_of(path) == Some(PRIVATE));
        }
        // Nothing is around an alias. Otherwise `@neocloud/../@neocloud-platform` would lead from one to the other.
        let is_around_aliases = path.as_os_str().is_empty();
        !is_around_aliases && path_in_app(path).is_some_and(|path| self.0.files.is_directory(&path))
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        let content = if file == Path::new(ENTRY_FILE) {
            self.entry()
        } else if has_library_prefix(file) {
            find(file).map(|source| source.as_bytes().to_vec())
        } else {
            let content = path_in_app(file).and_then(|path| self.0.files.get(&path));
            content.map(<[u8]>::to_vec)
        };
        content.ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
        let is_private = matches!(name, PRIVATE | ENTRY) && has_library_prefix(from);
        let is_offered = is_private || RESERVED.contains(&name);
        is_offered.then(|| PathBuf::from(format!("@{name}")))
    }

    fn has_schemes(&self) -> bool {
        true
    }

    fn offers_rust(&self, _: &str, from: &Path) -> bool {
        has_library_prefix(from)
    }

    fn module_to_allow(&self, file: &Path) -> Option<String> {
        let name = file.to_str().filter(|_| is_reserved(file))?;
        let name = name.strip_suffix(".luau").unwrap_or(name);
        Some(name.strip_suffix("/init").unwrap_or(name).to_owned())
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
    use std::{collections::BTreeMap, sync::LazyLock};

    use tokio::runtime::Runtime;

    use crate::{
        app::{AppFiles, Name},
        kv_store::KvStore,
        services::{self, Services},
    };

    use super::*;

    const BOTH: &str = r#"{ "apis": ["neocloud:http", "@neocloud/json"] }"#;

    /// Modules that load without a server, each with all that an app finds in it.
    const HELPERS: [(&str, &str); 8] = [
        ("env", "get"),
        ("json", "array decode encode null object"),
        ("kv", "delete get put"),
        ("log", "warn"),
        ("sql", "batch exec query"),
        ("unicode", "fold grapheme_count graphemes"),
        ("url", "parse"),
        ("uuid", "v4"),
    ];

    /// Names them all.
    const ALL: &str = r#"{
        "apis": ["neocloud:env", "neocloud:json", "neocloud:kv", "neocloud:log", "neocloud:sql", "neocloud:unicode", "neocloud:url", "neocloud:uuid"],
        "vars": { "NAMESPACE": "main" }
    }"#;

    /// Runs the script as the `main.luau` of an app with this manifest and these other files. It ends as if it had a handler, because no server is here.
    fn run(manifest: &str, files: &[(&str, &str)], script: &str) -> Result<(), String> {
        run_as("shop", manifest, files, script)
    }

    fn run_as(
        name: &str,
        manifest: &str,
        files: &[(&str, &str)],
        script: &str,
    ) -> Result<(), String> {
        /// In place of the server's.
        static SERVER: LazyLock<Runtime> = LazyLock::new(|| Runtime::new().unwrap());

        let own = [(manifest::FILE, manifest), ("main.luau", script)];
        let files = own.iter().chain(files);
        let files = files.map(|&(path, content)| (path.to_owned(), content.as_bytes().to_vec()));
        let files = AppFiles::from(files.collect::<BTreeMap<_, _>>());
        let app = App::new(Name::new(name).unwrap(), files)?;
        let services = {
            let _entered = SERVER.enter();
            Services::new(&app, Arc::new(KvStore::in_memory()))
        };
        let mut vm = Vm::new().unwrap();
        add_require(&mut vm, Arc::new(app)).unwrap();
        let ended = services::connect(Arc::new(services), || {
            vm.run(
                c"@@neocloud-platform/main.luau",
                b"require('@neocloud-entry')()",
            )
        });
        ended.map_err(|error| error.to_string())
    }

    #[track_caller]
    fn passes(script: &str) {
        run(BOTH, &[], script).unwrap();
    }

    #[test]
    fn our_own_files_are_not_optimized_further() {
        let main = str::from_utf8(MAIN).unwrap();
        for source in FILES.map(|(_, source)| source).into_iter().chain([main]) {
            assert!(source.starts_with("--!strict\n--!optimize 1\n"), "{source}");
        }
    }

    #[test]
    fn both_spellings_are_one_module() {
        passes(
            "local http = require('@neocloud/http')
            assert(rawequal(http, require('neocloud:http')))
            assert(rawequal(require('neocloud:json'), require('@neocloud/json')))
            for name in http do assert(name == 'on_request' or name == 'response', name) end
            assert(table.isfrozen(http))",
        );
    }

    #[test]
    fn an_app_gets_only_what_its_manifest_names() {
        let only_http = r#"{ "apis": ["@neocloud/http"] }"#;
        for (manifest, name, refusal) in [
            (only_http, "@neocloud/http", None),
            (only_http, "neocloud:http", None),
            (
                only_http,
                "@neocloud/json",
                Some("`@neocloud/json` is not in the `apis`"),
            ),
            (
                only_http,
                "neocloud:json",
                Some("`@neocloud/json` is not in the `apis`"),
            ),
            (
                "{}",
                "neocloud:http",
                Some("`@neocloud/http` is not in the `apis`"),
            ),
            (
                BOTH,
                "neocloud:cron",
                Some("does not offer `@neocloud/cron`"),
            ),
            (BOTH, "@neocloud/http/init", Some("could not resolve")),
        ] {
            let result = run(manifest, &[], &format!("require('{name}')"));
            let is_as_expected = match (&result, refusal) {
                (Ok(()), None) => true,
                (Err(error), Some(refusal)) => error.contains(refusal),
                _ => false,
            };
            assert!(is_as_expected, "{manifest} {name}: {result:?}");
        }
    }

    /// Also not by files or aliases of its own with these names.
    #[test]
    fn no_other_library_is_there() {
        let own = [
            (
                ".luaurc",
                r#"{ "aliases": {
                    "neocloud": "./mine", "neoc": "./mine", "lute": "./mine", "std": "./mine", "sqlx": "./mine", "rust": "./mine",
                    "a": "@neoc/json", "b": "@lute", "c": "@neocloud/cron"
                } }"#,
            ),
            ("mine/init.luau", "return 'mine'"),
            ("mine/json.luau", "return 'mine'"),
            ("@neoc/json.luau", "return 'mine'"),
        ];
        for files in [&own[..], &[]] {
            for name in [
                "@neoc/json",
                "neoc:json",
                "@NEOC/json",
                "@neoc/task",
                "@neoc/requests",
                "@lute/net/server",
                "@lute/task",
                "@lute",
                "@std",
                "@std/json",
                "@std/../json",
                "@sqlx",
                "@sqlx/native",
                "@rust/std",
                "@rust/lute",
                "@neocloud",
                "@neocloud/cron",
            ] {
                let error = run(BOTH, files, &format!("require('{name}')")).unwrap_err();
                let is_refused =
                    error.contains("NeoCloud does not offer `@") || error.contains("could not");
                assert!(is_refused, "{name}: {error}");
            }
        }
        for name in ["@a", "@b/net", "@c"] {
            let error = run(BOTH, &own, &format!("require('{name}')")).unwrap_err();
            assert!(
                error.contains("NeoCloud does not offer `@"),
                "{name}: {error}"
            );
        }
        // Its own path is no alias.
        run(BOTH, &own, "assert(require('./@neoc/json') == 'mine')").unwrap();
    }

    #[test]
    fn an_app_cannot_load_what_the_platform_is_made_with() {
        let own = [(
            ".luaurc",
            r#"{ "aliases": { "a": "@neocloud-host/server", "b": "@neocloud-platform/http", "c": "/@neocloud-platform/http" } }"#,
        )];
        // After the platform has loaded them all.
        let script = "require('@neocloud/http')
            for _, name in {
                '@neocloud-host/server', 'neocloud-host:server', '@neocloud-host/json', '@neocloud-host/garbage', '@neocloud-platform/http',
                'neocloud-platform:http', '@neocloud-platform/main', '@neocloud-entry', './@neocloud-platform/http', '../@neocloud-platform/http',
                '@self/../@neocloud-platform/http', '@neocloud/../neocloud-platform/http', '@neocloud/../@neocloud-platform/http', '@a', '@b', '@c',
            } do
                assert(not pcall(require, name), name)
            end
            assert(load == nil and loadstring == nil and getfenv == nil)";
        run(BOTH, &own, script).unwrap();
    }

    #[test]
    fn each_helper_is_there_only_for_an_app_that_names_it() {
        for (helper, names) in HELPERS {
            let script = format!(
                "local helper = require('@neocloud/{helper}')
                assert(rawequal(helper, require('neocloud:{helper}')) and table.isfrozen(helper))
                local names = {{}}
                for name in helper do table.insert(names, name) end
                table.sort(names)
                assert(table.concat(names, ' ') == '{names}', table.concat(names, ' '))"
            );
            run(
                &format!(r#"{{ "apis": ["@neocloud/{helper}"] }}"#),
                &[],
                &script,
            )
            .unwrap();

            // Also not if the app has all others.
            let others = HELPERS.iter().filter(|(other, _)| *other != helper);
            let others = others.map(|(other, _)| format!("\"@neocloud/{other}\""));
            let others = others.collect::<Vec<_>>().join(", ");
            for name in [format!("@neocloud/{helper}"), format!("neocloud:{helper}")] {
                let manifest = format!(r#"{{ "apis": [{others}] }}"#);
                let error = run(&manifest, &[], &format!("require('{name}')")).unwrap_err();
                let refusal = format!("`@neocloud/{helper}` is not in the `apis`");
                assert!(error.contains(&refusal), "{name}: {error}");
            }
        }
    }

    #[test]
    fn no_app_gets_the_functions_behind_the_helpers() {
        let own = [(
            ".luaurc",
            r#"{ "aliases": { "a": "@neocloud-host/sql", "b": "@neocloud-host", "c": "@neocloud-platform/sql" } }"#,
        )];
        let helpers = HELPERS.map(|(helper, _)| format!("'{helper}'")).join(", ");
        // Before and after the platform has loaded them all.
        let script = format!(
            "local helpers = {{ {helpers} }}
            for _ = 1, 2 do
                for _, helper in helpers do
                    for _, start in {{ '@neocloud-host/', 'neocloud-host:', '@NEOCLOUD-HOST/', '@neocloud/../@neocloud-host/', '@b/' }} do
                        assert(not pcall(require, start .. helper), start .. helper)
                    end
                end
                for _, name in {{ '@a', '@c', '@neocloud-platform/sql', '@neocloud-platform/json', '@internal/errors' }} do
                    assert(not pcall(require, name), name)
                end
                for _, helper in helpers do require('@neocloud/' .. helper) end
            end"
        );
        run(ALL, &own, &script).unwrap();
    }

    const PUBLISHER: &str = r#"{ "resource_allowlist": ["kv://apps/registry"] }"#;
    const DESKTOP: &str = r#"{
        "app": "apps",
        "resources": { "kv": { "registry": { "share": "*" } } },
        "resource_allowlist": ["kv://apps/registry"]
    }"#;

    #[test]
    fn only_the_allowlist_gives_an_app_the_registry() {
        let is_not_listed = Some("`kv://apps/registry` is not in the `resource_allowlist`");
        for (app, manifest, refusal) in [
            ("notes", PUBLISHER, None),
            ("apps", DESKTOP, None),
            ("notes", "{}", is_not_listed),
            // It has `@neocloud/kv`.
            ("notes", ALL, is_not_listed),
            (
                "apps",
                PUBLISHER,
                Some("`kv://apps/registry` is not in the `resources`"),
            ),
        ] {
            for name in ["kv://apps/registry", "@kv/apps/registry"] {
                let result = run_as(app, manifest, &[], &format!("require('{name}')"));
                let is_as_expected = match (&result, refusal) {
                    (Ok(()), None) => true,
                    (Err(error), Some(refusal)) => error.contains(refusal),
                    _ => false,
                };
                assert!(is_as_expected, "{app} {manifest} {name}: {result:?}");
            }
        }
        let error = run(PUBLISHER, &[], "require('neocloud:kv')").unwrap_err();
        assert!(
            error.contains("`@neocloud/kv` is not in the `apis`"),
            "{error}"
        );
    }

    #[test]
    fn the_registry_opens_nothing_else() {
        let own = [
            (
                ".luaurc",
                r#"{ "aliases": {
                    "kv": "./mine", "a": "@kv/apps/registry", "b": "@neocloud-platform/registry", "c": "@kv/apps/other", "d": "@neocloud-host/kv"
                } }"#,
            ),
            ("mine/apps/registry.luau", "return 'mine'"),
            ("mine/apps/other.luau", "return 'mine'"),
        ];
        let script = "local registry = require('kv://apps/registry')
            assert(registry ~= 'mine' and rawequal(registry, require('@kv/apps/registry')))
            assert(table.isfrozen(registry))
            local names = {}
            for name in registry do table.insert(names, name) end
            table.sort(names)
            assert(table.concat(names, ' ') == 'list put', table.concat(names, ' '))
            for _, name in {
                '@neocloud-platform/registry', 'neocloud-platform:registry', '@neocloud-host/kv', 'neocloud-host:kv', '@b', '@c', '@d',
                'kv://apps/other', 'kv://notes/registry', 'kv://APPS/registry', 'kv:registry', 'kv:apps', '@kv', '@kv/apps', '@kv/registry',
                'kv://apps/registry/more', '@kv/apps/registry/more', '@kv/apps/registry/init', 'kv://apps/registry?a=b', 'kv://apps/%72egistry',
                '@kv/../@neocloud-platform/registry', '@kv/apps/../../@neocloud-platform/registry', '@kv/apps/registry/../../../@neocloud-host/kv',
                'sql://apps/registry', 'ipc://apps/registry', 'queue://apps/registry', 'neocloud://apps/registry',
            } do
                assert(not pcall(require, name), name)
            end";
        run(PUBLISHER, &own, script).unwrap();

        // Neither an alias of its own nor one for the registry is a way around the manifest.
        for name in ["kv://apps/registry", "@kv/apps/registry", "@a"] {
            let error = run("{}", &own, &format!("require('{name}')")).unwrap_err();
            let refusal = "`kv://apps/registry` is not in the `resource_allowlist`";
            assert!(error.contains(refusal), "{name}: {error}");
        }
    }

    #[test]
    fn apps_reach_their_values_and_the_registry() {
        let script = "local kv = require('neocloud:kv')
            assert(kv.get('settings') == nil)
            kv.put('settings', { theme = 'dark' })
            assert(kv.get('settings'):get('theme') == 'dark')
            assert(kv.delete('settings') and not kv.delete('settings'))";
        run(ALL, &[], script).unwrap();

        // It is held until the version is live, so the list does not have it yet.
        let script = "local registry = require('kv://apps/registry')
            registry:put('apps', { title = 'Apps' })
            assert(registry:list({ limit = 1000 }):len() == 0)
            registry:put('notes', { title = 'Notes' })";
        let error = run_as("apps", DESKTOP, &[], script).unwrap_err();
        let is_at_line = error.starts_with("./main.luau:4: ");
        assert!(
            is_at_line && error.contains("under its own name"),
            "{error}"
        );

        // No owner is here that shares it.
        let script = "require('kv://apps/registry'):put('notes', { title = 'Notes' })";
        let error = run_as("notes", PUBLISHER, &[], script).unwrap_err();
        assert!(error.contains("is not shared with this app"), "{error}");
    }

    #[test]
    fn apps_get_urls_uuids_and_unicode() {
        let script = "local url = require('@neocloud/url')
            local info = url.parse('WSS://ann:pw@Host.test:443/a/../acp?key=1#top')
            assert(info.href == 'wss://ann:pw@host.test/acp?key=1#top' and info.host == 'host.test')
            assert(info.username == 'ann' and info.password == 'pw' and info.query == 'key=1' and info.fragment == 'top')
            assert(url.parse('pears') == nil and not pcall(url.parse))
            local uuid = require('@neocloud/uuid')
            assert(string.match(uuid.v4(), '^%x+%-%x+%-4%x+%-[89ab]%x+%-%x+$') and uuid.v4() ~= uuid.v4())
            local unicode = require('@neocloud/unicode')
            assert(unicode.fold('CAFÉ') == 'café' and unicode.grapheme_count('👍🏽é') == 2)
            assert(table.concat(unicode.graphemes('👍🏽é'), '|') == '👍🏽|é')";
        run(ALL, &[], script).unwrap();
    }

    #[test]
    fn an_app_reads_only_the_variables_of_its_manifest() {
        // Cargo sets this one for each test.
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        let script = "local env = require('@neocloud/env')
            assert(env.get('NAMESPACE') == 'main' and env.get('namespace') == nil)
            assert(env.get('CARGO_MANIFEST_DIR') == nil and env.get('PATH') == nil)";
        run(ALL, &[], script).unwrap();
        let without = r#"{ "apis": ["neocloud:env"] }"#;
        let script = "assert(require('neocloud:env').get('NAMESPACE') == nil)";
        run(without, &[], script).unwrap();
    }

    /// The calls of Containers and Pages. A test in `settings.rs` has what becomes of the fields.
    #[test]
    fn an_app_can_warn() {
        let script = "local log = require('@neocloud/log')
            log.warn('Docker refused a request', { status = 409, error = 'in use' })
            log.warn('Pages could not register itself on the desktop', { error = tostring(nil) })
            log.warn('pears')
            log.warn('pears', { list = {} })";
        let error = run(ALL, &[], script).unwrap_err();
        let expected = "./main.luau:5: the fields of a warning are texts, numbers and booleans";
        assert!(error.starts_with(expected), "{error}");
    }

    #[test]
    fn a_problem_with_sql_is_at_the_line_of_the_script() {
        for (call, problem) in [
            // No database is here.
            (
                "sql.query('SELECT 1')",
                "this NeoCloud has no database for apps",
            ),
            (
                "sql.exec('SELECT $1', { 'a' })",
                "this NeoCloud has no database for apps",
            ),
            (
                "sql.batch({ { sql = 'SELECT $1', params = { json.array() }, rows = true } })",
                "this NeoCloud has no database for apps",
            ),
            ("sql.query(1)", "the SQL is a text"),
            ("sql.exec('SELECT $1', 'a')", "the parameters are a list"),
            (
                "sql.query('SELECT $1', { a = 1 })",
                "the parameters are a list",
            ),
            (
                "sql.query('SELECT $1', { print })",
                "a value of the type function is no JSON",
            ),
            ("sql.batch('SELECT 1')", "the statements are a list"),
        ] {
            let script = format!(
                "local sql, json = require('neocloud:sql'), require('neocloud:json')\n{call}"
            );
            let error = run(ALL, &[], &script).unwrap_err();
            let is_at_line = error.starts_with("./main.luau:2: ");
            assert!(is_at_line && error.contains(problem), "{call}: {error}");
        }
    }

    #[test]
    fn json_goes_from_text_to_text_as_it_was() {
        passes(
            r#"local json = require('@neocloud/json')
            local source = '{"a":[],"b":{},"c":null,"d":[1,null,{"e":null,"f":[[]]}],"g":"é"}'
            local value = json.decode(source)
            assert(json.encode(value) == source, json.encode(value))
            -- Also inside of others, and by its parts.
            local outer = json.object()
            outer:set('list', json.array())
            outer:get('list'):push(value)
            assert(json.encode(outer) == '{"list":[' .. source .. ']}')
            assert(json.encode(value:get('d')) == '[1,null,{"e":null,"f":[[]]}]')
            assert(value:get('c') == nil and value:get('d'):len() == 3 and value:get('d'):get(2) == nil)
            -- Plain data.
            assert(json.encode({ list = { 1, 2.5 }, name = 'a"b', no = false }) == '{"list":[1,2.5],"name":"a\\"b","no":false}')
            assert(json.encode(json.decode('{"a":[],"b":{}}'):to_table()) == '{"a":[],"b":{}}')
            assert(json.encode({}) == '{}' and json.encode(json.array()) == '[]')
            assert(json.encode(nil) == 'null' and json.encode('a') == '"a"' and json.encode(3) == '3')
            assert(json.decode('null') == nil and json.decode('"a"') == 'a' and json.decode(' 2.5 ') == 2.5 and json.decode('false') == false)"#,
        );
    }

    #[test]
    fn the_file_that_runs_first_keeps_its_name_its_lines_and_its_neighbours() {
        let nested = r#"{ "entry": "src/app.luau" }"#;
        let files = [
            (
                "src/app.luau",
                "local pears = require('./pears')\nerror(pears) -- the end",
            ),
            ("src/pears.luau", "return 'ripe'"),
        ];
        let error = run(nested, &files, "").unwrap_err();
        assert_eq!(error, "./src/app.luau:2: ripe");
        let error = run("{}", &[], "local x = 1\nlocal = 2").unwrap_err();
        assert!(error.starts_with("./main.luau:2: "), "{error}");
        // What it returns is for nobody yet, and it can also return nothing.
        run("{}", &[], "return { list = function() end }").unwrap();
    }

    #[test]
    fn handles_lead_into_one_document() {
        passes(
            "local json = require('@neocloud/json')
            local note = json.object()
            assert(type(note) == 'userdata' and note:len() == 0 and note:get('title') == nil)
            note:set('title', 'Pears')
            note:set('count', 3)
            note:set('is_ripe', false)
            note:set('gone', nil)
            note:set('tags', { 'fruit', 'green' })
            assert(note:get('title') == 'Pears' and note:get('count') == 3 and note:get('is_ripe') == false)
            assert(note:get('gone') == nil and note:len() == 5)
            local tags = note:get('tags')
            tags:push('new')
            tags:set(1, 'Fruit')
            assert(note:get('tags'):len() == 3 and note:get('tags'):get(1) == 'Fruit')
            assert(tags:get(4) == nil and tags:get(0) == nil)
            local list = json.array()
            list:push(note)
            note:set('title', 'Plums')
            assert(list:get(1):get('title') == 'Pears')
            note:set('self', note)
            assert(note:get('self'):get('self') == nil)",
        );
    }

    #[test]
    fn a_table_comes_back_as_it_was() {
        passes(
            "local json = require('@neocloud/json')
            local object = json.object()
            object:set('value', { list = { 1, 2.5, { a = 'b' } }, empty = {}, no = false, large = 2 ^ 52 })
            local value = object:to_table().value
            assert(value.list[2] == 2.5 and value.list[3].a == 'b' and value.no == false and value.large == 2 ^ 52)
            assert(next(value.empty) == nil)
            local count = 0
            for _, item in value.list do count += 1 end
            assert(count == 3 and #value.list == 3)
            -- An empty array stays one.
            object:set('list', json.array():to_table())
            object:get('list'):push(1)
            assert(not pcall(function() object:get('value'):get('empty'):push(1) end))",
        );
    }

    #[test]
    fn an_array_from_to_table_keeps_each_null() {
        passes(
            "local json = require('@neocloud/json')
            for _, source in { '[1,null,2]', '[1,null]', '[null]', '[null,null,3]', '{\"a\":[[null],null]}' } do
                local value = json.decode(source):to_table()
                assert(json.encode(value) == source, json.encode(value))
                local outer = json.array()
                outer:push(value)
                assert(json.encode(outer) == '[' .. source .. ']', json.encode(outer))
            end
            -- The script can still change it.
            local list = json.decode('[1,null,3]'):to_table()
            list[2], list[4] = 2, 4
            assert(json.encode(list) == '[1,2,3,4]')
            list[6] = 6
            assert(not pcall(json.encode, list))
            list[6], list.name = nil, 'a'
            assert(not pcall(json.encode, list))
            -- Without a `null`, it gets shorter as any other table.
            local short = json.decode('[1,2,3]'):to_table()
            table.remove(short)
            assert(json.encode(short) == '[1,2]')",
        );
    }

    #[test]
    fn an_array_from_to_table_is_as_long_as_the_script_makes_it() {
        passes(
            "local json = require('@neocloud/json')
            local function list() return json.decode('[1,null,2]'):to_table() end
            local compacted = list()
            assert(#compacted == 3 and compacted[2] == json.null)
            compacted[2] = compacted[3]
            compacted[3] = nil
            assert(json.encode(compacted) == '[1,2]', json.encode(compacted))
            local cleared = list()
            table.clear(cleared)
            assert(json.encode(cleared) == '[]', json.encode(cleared))
            local removed = list()
            table.remove(removed)
            assert(json.encode(removed) == '[1,null]', json.encode(removed))
            -- A place without anything is no `null`.
            local gap = list()
            gap[2] = nil
            assert(not pcall(json.encode, gap))",
        );
    }

    #[test]
    fn an_object_from_to_table_keeps_each_null() {
        passes(
            r#"local json = require('@neocloud/json')
            local source = '{"a":null,"b":{"c":null,"d":[null]},"e":1}'
            local value = json.decode(source):to_table()
            assert(value.a == json.null and value.b.c == json.null and value.b.d[1] == json.null)
            assert(json.encode(value) == source, json.encode(value))
            value.e, value.f = 2, json.null
            assert(json.encode(value) == '{"a":null,"b":{"c":null,"d":[null]},"e":2,"f":null}', json.encode(value))
            -- Without its name, it is gone.
            value.a, value.b = nil, nil
            assert(json.encode(value) == '{"e":2,"f":null}', json.encode(value))"#,
        );
    }

    #[test]
    fn null_is_one_value_that_nobody_can_change() {
        passes(
            r#"local json = require('@neocloud/json')
            local http = require('@neocloud/http')
            local null = json.null
            assert(null ~= nil and typeof(null) == 'null' and tostring(null) == 'null')
            assert(getmetatable(null) == 'the JSON null')
            assert(not pcall(function() null.a = 1 end) and not pcall(setmetatable, null, {}))
            assert(json.encode(null) == 'null' and json.encode({ null, a = nil }) == '[null]')
            assert(http.response(200, null).status == 200)
            -- Handles take it as they do `nil`, and still give `nil`.
            local object, array = json.object(), json.array()
            object:set('a', null)
            object:set('b', nil)
            object:set('c', { null })
            assert(object:get('a') == nil and object:get('b') == nil and object:get('c'):get(1) == nil)
            assert(json.encode(object) == '{"a":null,"b":null,"c":[null]}', json.encode(object))
            array:push(null)
            array:push(1)
            array:set(2, null)
            assert(array:len() == 2 and array:get(1) == nil and json.encode(array) == '[null,null]')
            assert(json.decode('null') == nil)"#,
        );
    }

    #[test]
    fn kv_and_sql_take_null_from_a_table() {
        let script = r#"local json, kv, sql = require('@neocloud/json'), require('@neocloud/kv'), require('@neocloud/sql')
            kv.put('a', json.decode('{"a":null,"b":[null]}'):to_table())
            assert(json.encode(kv.get('a')) == '{"a":null,"b":[null]}')
            kv.put('a', json.null)
            assert(kv.get('a') == nil and kv.delete('a'))
            -- It gets as far as the database, which is not here.
            local ok, problem = pcall(sql.query, 'SELECT $1, $2', { json.null, { a = json.null } })
            assert(not ok and string.find(problem, 'has no database for apps', 1, true), problem)"#;
        run(ALL, &[], script).unwrap();
    }

    #[test]
    fn an_integer_that_luau_has_not_stays_in_its_handle() {
        passes(
            r#"local json = require('@neocloud/json')
            for _, integer in { '9007199254740993', '-9007199254740993', '9223372036854775807', '18446744073709551615' } do
                local source = `\{"id":{integer},"list":[{integer}]}`
                local value = json.decode(source)
                for _, read in {
                    function() return value:get('id') end,
                    function() return value:get('list'):get(1) end,
                    function() return value:to_table() end,
                    function() return value:get('list'):to_table() end,
                    function() return json.decode(integer) end,
                } do
                    local ok, problem = pcall(read)
                    assert(not ok and string.find(problem, `the integer {integer} has no exact Luau number`, 1, true), problem)
                    assert(string.find(problem, './main.luau:', 1, true) == 1, problem)
                    assert(not string.find(problem, 'is not JSON', 1, true), problem)
                end
                local outer = json.array()
                outer:push(value)
                assert(json.encode(value) == source and json.encode(outer) == `[{source}]`)
            end
            -- Those that it has go there and back, also beyond 2^53.
            for _, integer in {
                '9007199254740992', '9007199254740994', '1152921504606846976', '-9223372036854775808', '9223372036854775808', '18446744073709549568',
            } do
                local value = json.decode(`[{integer}]`)
                assert(json.encode(value:to_table()) == `[{integer}]`, json.encode(value:to_table()))
                assert(json.encode(value:get(1)) == integer, json.encode(value:get(1)))
            end"#,
        );
    }

    #[test]
    fn the_deepest_json_can_be_read_back() {
        passes(
            "local json = require('@neocloud/json')
            local value = {}
            for _ = 2, 127 do value = { value } end
            local text = json.encode(value)
            assert(json.encode(json.decode(text)) == text)
            assert(json.encode(json.decode(text):to_table()) == text)
            assert(not pcall(json.encode, { value }))
            assert(not pcall(json.decode, '[' .. text .. ']'))",
        );
    }

    #[test]
    fn what_is_no_json_is_an_error_at_the_line_of_the_script() {
        for (call, problem) in [
            ("array:push({ 1, a = 2 })", "a table with gaps"),
            ("array:push({ [1] = 1, [3] = 3 })", "a table with gaps"),
            ("array:push({ [true] = 1 })", "a table with gaps"),
            ("array:push(0 / 0)", "is no JSON"),
            ("array:push({ math.huge })", "is no JSON"),
            (
                "array:push(print)",
                "a value of the type function is no JSON",
            ),
            (
                "array:push({ array })",
                "a plain table cannot hold a JSON handle",
            ),
            ("array:push('\\255')", "a text in JSON must be UTF-8"),
            ("array:push(endless)", "more than 127 tables in each other"),
            ("array:set(3, 1)", "the JSON array has 0 items"),
            ("array:get('a')", "whole numbers as places"),
            ("object:get(1)", "texts as names"),
            ("object.get(array, 'a')", "a JSON object expected"),
            ("json.object({})", "json.object takes nothing"),
            ("json.decode('{')", "the text is not JSON: "),
            ("json.decode('1 2')", "the text is not JSON: "),
            ("json.decode(1)", "json.decode takes a text"),
            (
                "json.encode({ print })",
                "a value of the type function is no JSON",
            ),
            ("json.encode({ 1, a = 2 })", "a table with gaps"),
        ] {
            let script = format!(
                "local json = require('@neocloud/json')
                local array, object, endless = json.array(), json.object(), {{}}
                endless[1] = endless
                {call}"
            );
            let error = run(BOTH, &[], &script).unwrap_err();
            let is_at_line = error.starts_with("./main.luau:4: ");
            assert!(is_at_line && error.contains(problem), "{call}: {error}");
        }
    }

    #[test]
    fn handles_that_are_garbage_do_not_use_up_the_room() {
        passes(
            "local json = require('@neocloud/json')
            local large = string.rep('x', 8 * 1024 * 1024)
            for _ = 1, 30 do json.array():push(large) end
            local kept = {}
            local ok, problem = pcall(function()
                for place = 1, 30 do
                    kept[place] = json.array()
                    kept[place]:push(large)
                end
            end)
            assert(not ok and string.find(problem, 'more than 64 MiB', 1, true), problem)",
        );
    }

    #[test]
    fn a_response_is_checked_where_it_is_made() {
        passes(
            "local http = require('@neocloud/http')
            assert(http.response(404).status == 404)
            assert(http.response(201, 'pears', { ['X-Count'] = 3 }).status == 201)
            for _, arguments in { { '200' }, { 100 }, { 200.5 }, { 200, print }, { 200, '', 'a' }, { 200, '', { 1 } } } do
                local ok, problem = pcall(function() http.response(table.unpack(arguments)) end)
                assert(not ok and string.find(problem, './main.luau:', 1, true) == 1, problem)
            end
            assert(not pcall(http.on_request, 'pears'))",
        );
    }
}
