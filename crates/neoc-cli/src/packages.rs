//! The linked modules that scripts get. No project, flag or script can change them. All other packages are installed, and found as files.

use luau_vm::Module;

use crate::program;

/// Rust's standard library. [`program::CHANGES_IN_STD`] stays behind the module that it changes.
pub const MODULES: &[Module] = &[rust_std::MODULE, program::CHANGES_IN_STD];

#[cfg(test)]
mod tests {
    use std::{ffi::CString, fs, path::Path};

    use neoc_disk::StartDirectory;

    use crate::{OtherVms, arguments::Arguments, files::ScriptFiles, new_vm, permissions::Grants};

    /// What `neoc` checks of `--allow`.
    fn grants(allowed: &[&str], script: &Path) -> Result<Grants, String> {
        let arguments = Arguments {
            about: None,
            wants_native_code: true,
            allowed: allowed.iter().map(|&name| name.to_owned()).collect(),
            allows_everything: false,
            can_ask: false,
            forgets: false,
            of_script: Vec::new(),
        };
        Grants::new(
            &arguments,
            Vec::new(),
            &StartDirectory::of_process(),
            Some(script),
        )
    }

    /// Runs `script` as the `main.luau` of this folder, as `neoc` would: in its first VM, and in another one with the same grants.
    fn run(allowed: &[&str], folder: &Path, script: &str) -> [Result<(), String>; 2] {
        let main = folder.join("main.luau");
        [false, true].map(|is_other_vm| {
            let start_directory = StartDirectory::of_process();
            let permissions = grants(allowed, &main)?;
            let shared = permissions.of_all_vms();
            let origins = shared.native_origins();
            let files = ScriptFiles::without_sources(start_directory.clone(), origins);
            let permissions = if is_other_vm {
                shared.for_other_vm()
            } else {
                permissions
            };
            let other_vms = OtherVms {
                start_directory,
                permissions: shared,
                wants_native_code: true,
            };
            let mut vm = new_vm(files, permissions, other_vms)?;
            let name = [b"@", main.as_os_str().as_encoded_bytes()].concat();
            let result = vm.run(&CString::new(name).unwrap(), script.as_bytes());
            result.map_err(|error| error.to_string())
        })
    }

    /// The script runs if there is no `refusal`, and else fails with it.
    fn check(allowed: &[&str], folder: &Path, script: &str, refusal: Option<&str>) {
        for result in run(allowed, folder, script) {
            let is_as_expected = match (&result, refusal) {
                (Ok(()), None) => true,
                (Err(error), Some(reason)) => error.contains(reason),
                _ => false,
            };
            assert!(
                is_as_expected,
                "{allowed:?}, {script}: {result:?}, not {refusal:?}"
            );
        }
    }

    #[test]
    fn scripts_have_the_library_of_rust_and_no_other() {
        let folder = tempfile::tempdir().unwrap();
        let script = "local std = require('@rust/std')
            assert(std.primitive and std.cmp)";
        check(&[], folder.path(), script, None);
        for alias in ["std", "neoc"] {
            let script = format!("require('@{alias}/fs')");
            let refusal = format!("@{alias} is not a valid alias");
            check(&[], folder.path(), &script, Some(&refusal));
        }
    }

    #[test]
    fn a_project_has_all_aliases_but_the_one_of_rust() {
        let folder = tempfile::tempdir().unwrap();
        let aliases = r#"{ "aliases": { "std": "./installed", "rust": "./installed" } }"#;
        fs::write(folder.path().join(".luaurc"), aliases).unwrap();
        let installed = folder.path().join("installed");
        fs::create_dir(&installed).unwrap();
        for name in ["fs.luau", "std.luau"] {
            fs::write(installed.join(name), "return 'installed'").unwrap();
        }
        let script = "assert(require('@std/fs') == 'installed')
            assert(require('@rust/std') ~= 'installed')";
        check(&[], folder.path(), script, None);
    }

    #[test]
    fn a_grant_for_one_module_gives_nothing_of_another() {
        let folder = tempfile::tempdir().unwrap();
        let script = "assert(require('@rust/std').fs.exists)";
        check(&["@rust/std/fs"], folder.path(), script, None);
        check(&["@rust/std"], folder.path(), script, None);
        let denied = "permission denied for module `@rust/std/fs`";
        check(&[], folder.path(), script, Some(denied));
        let script = "print(require('@rust/std').process)";
        let denied = "permission denied for module `@rust/std/process`";
        check(&["@rust/std/fs"], folder.path(), script, Some(denied));
    }

    #[test]
    fn only_linked_modules_can_be_allowed_with_an_at_sign() {
        let folder = tempfile::tempdir().unwrap();
        let script = folder.path().join("main.luau");
        // The error for a name that no module has lists all others.
        let error = grants(&["@none/such"], &script).err().unwrap();
        assert!(
            error.contains("there is no module `@none/such` to allow"),
            "{error}"
        );
        let (_, names) = error.split_once("to allow, only: ").unwrap();
        let names: Vec<_> = names.split(", ").collect();
        assert!(names.contains(&"@rust/std/fs"), "{names:?}");
        assert!(
            names.iter().all(|name| name.starts_with("@rust/std")),
            "{names:?}"
        );
    }

    #[test]
    fn a_native_module_needs_a_grant_before_it_is_opened() {
        let folder = tempfile::tempdir().unwrap();
        let pears = folder.path().join("pears");
        fs::create_dir(&pears).unwrap();
        fs::write(pears.join("native.luau"), "return nil").unwrap();
        fs::write(pears.join(neoc_module::files::library()), "no library").unwrap();
        let script = "require('./pears/native')";
        let denied = "permission denied for module `pears`";
        check(&[], folder.path(), script, Some(denied));
        for result in run(&["pears"], folder.path(), script) {
            let error = result.unwrap_err();
            assert!(!error.contains("permission denied"), "{error}");
            assert!(error.contains(&neoc_module::files::library()), "{error}");
        }
    }
}
