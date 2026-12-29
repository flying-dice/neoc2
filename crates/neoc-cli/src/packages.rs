//! The linked packages that scripts get. neoc selects them, and no project, flag or script can.

use luau_vm::Module;
use lute_library::files::Library;

use crate::{opening, program, stdio};

/// All of Lute's come first. [`program::CHANGES_IN_STD`] stays behind the module that it changes.
const MODULES: &[Module] = &[
    lute_library::LUTE,
    program::MODULE,
    stdio::MODULE,
    opening::MODULE,
    lute_library::LUAU,
    lute_library::TASK,
    lute_library::VM,
    lute_library::TIME,
    lute_library::CRYPTO,
    lute_library::HANDLES,
    lute_library::REQUESTS,
    rust_std::MODULE,
    program::CHANGES_IN_STD,
];

/// Lute's library, and Rust's standard library.
#[derive(Clone, Copy)]
pub struct Packages {
    lute: bool,
    rust_std: bool,
}

impl Packages {
    /// What `neoc` gives scripts.
    pub const SHIPPED: Self = Self {
        lute: true,
        rust_std: true,
    };

    /// The modules in Rust that belong to the selected packages.
    pub fn modules(self) -> &'static [Module] {
        let is_of_lute = |module: &Module| module.name != rust_std::MODULE.name;
        let (lute, rust_std) = MODULES.split_at(MODULES.partition_point(is_of_lute));
        match (self.lute, self.rust_std) {
            (true, true) => MODULES,
            (true, false) => lute,
            (false, true) => rust_std,
            (false, false) => &[],
        }
    }

    pub fn library(self) -> Library {
        Library {
            is_offered: self.lute,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{ffi::CString, fs, path::Path};

    use neoc_disk::StartDirectory;

    use super::*;
    use crate::{
        OtherVms, arguments::Arguments, files::FilesAndLibrary, new_vm, permissions::Grants,
    };

    const NONE: Packages = Packages {
        lute: false,
        rust_std: false,
    };
    const LUTE: Packages = Packages {
        lute: true,
        rust_std: false,
    };
    const RUST_STD: Packages = Packages {
        lute: false,
        rust_std: true,
    };
    const BOTH: Packages = Packages::SHIPPED;
    const SELECTIONS: [Packages; 4] = [NONE, LUTE, RUST_STD, BOTH];

    /// What `neoc` checks of `--allow`.
    fn grants(packages: Packages, allowed: &[&str], script: &Path) -> Result<Grants, String> {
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
            packages,
            &StartDirectory::of_process(),
            Some(script),
        )
    }

    /// Runs `script` as the `main.luau` of this folder, as `neoc` with these packages would.
    fn run(
        packages: Packages,
        allowed: &[&str],
        folder: &Path,
        script: &str,
    ) -> Result<(), String> {
        let main = folder.join("main.luau");
        let start_directory = StartDirectory::of_process();
        let permissions = grants(packages, allowed, &main)?;
        let files = FilesAndLibrary::new(
            start_directory.clone(),
            packages,
            None,
            permissions.of_all_vms().native_origins(),
        );
        let other_vms = OtherVms {
            packages,
            start_directory,
            permissions: permissions.of_all_vms(),
            wants_native_code: true,
        };
        let mut vm = new_vm(files, permissions, other_vms)?;
        let name = [b"@", main.as_os_str().as_encoded_bytes()].concat();
        let result = vm.run(&CString::new(name).unwrap(), script.as_bytes());
        result.map_err(|error| error.to_string())
    }

    /// The script runs if there is no `refusal`, and else fails with it.
    fn check(
        packages: Packages,
        allowed: &[&str],
        folder: &Path,
        script: &str,
        refusal: Option<&str>,
    ) {
        let result = run(packages, allowed, folder, script);
        let is_as_expected = match (&result, refusal) {
            (Ok(()), None) => true,
            (Err(error), Some(reason)) => error.contains(reason),
            _ => false,
        };
        let Packages { lute, rust_std } = packages;
        assert!(
            is_as_expected,
            "lute {lute}, rust_std {rust_std}, {allowed:?}, {script}: {result:?}, not {refusal:?}"
        );
    }

    #[test]
    fn scripts_get_the_selected_packages_alone_in_each_vm() {
        let folder = tempfile::tempdir().unwrap();
        let child = "return {
            has_rust_std = function() return (pcall(require, '@rust/std')) end,
            has_lute = function() return (pcall(require, '@lute/time')) end,
        }";
        fs::write(folder.path().join("child.luau"), child).unwrap();
        for packages in SELECTIONS {
            let no_lute = (!packages.lute).then_some("@lute is not a valid alias");
            let script = "require('@lute/time')";
            check(packages, &[], folder.path(), script, no_lute);
            let no_rust_std = match (packages.lute, packages.rust_std) {
                (_, true) => None,
                // `@rust/lute` is there.
                (true, false) => Some("could not resolve child component \"std\""),
                (false, false) => Some("@rust is not a valid alias"),
            };
            let script = "local std = require('@rust/std')
                assert(std.primitive and std.cmp)";
            check(packages, &[], folder.path(), script, no_rust_std);
            if packages.lute {
                let script = format!(
                    "local other = require('@lute/vm').create('./child')
                    assert(other.has_lute())
                    assert(other.has_rust_std() == {})",
                    packages.rust_std
                );
                check(packages, &[], folder.path(), &script, None);
            }
        }
    }

    #[test]
    fn a_grant_for_one_package_gives_nothing_of_the_other() {
        let folder = tempfile::tempdir().unwrap();
        let denied = |module: &str| format!("permission denied for module `{module}`");
        let check = |allowed, script, refused: Option<&str>| {
            let refusal = refused.map(denied);
            check(BOTH, &[allowed], folder.path(), script, refusal.as_deref());
        };
        let rust_fs = "@rust/std/fs";
        check(rust_fs, "assert(require('@rust/std').fs.exists)", None);
        check(
            rust_fs,
            "print(require('@rust/std').process)",
            Some("@rust/std/process"),
        );
        check(rust_fs, "require('@lute/fs')", Some("@lute/fs"));
        check(rust_fs, "print(require('@rust/lute').fs)", Some("@lute/fs"));
        check("@lute/fs", "require('@lute/fs')", None);
        check("@lute/fs", "assert(require('@rust/lute').fs)", None);
        check("@lute/fs", "print(require('@rust/std').fs)", Some(rust_fs));
    }

    #[test]
    fn only_the_names_of_selected_packages_can_be_allowed() {
        let folder = tempfile::tempdir().unwrap();
        let script = folder.path().join("main.luau");
        // The error for a name that no module has lists all others.
        let names = |packages| {
            let error = grants(packages, &["@none/such"], &script).err().unwrap();
            let (_, names) = error.split_once("to allow, only: ").unwrap();
            let names = names.split(", ").filter(|name| !name.is_empty());
            names.map(str::to_owned).collect::<Vec<_>>()
        };
        let both = names(BOTH);
        let (of_rust_std, of_lute): (Vec<_>, Vec<_>) = both
            .into_iter()
            .partition(|name| name.starts_with("@rust/std"));
        assert!(of_rust_std.contains(&"@rust/std/fs".to_owned()));
        assert!(of_lute.contains(&"@lute/fs".to_owned()));
        assert_eq!(names(RUST_STD), of_rust_std);
        assert_eq!(names(LUTE), of_lute);
        assert_eq!(names(NONE), Vec::<String>::new());
        for (packages, name) in [(LUTE, "@rust/std/fs"), (RUST_STD, "@lute/fs")] {
            let error = grants(packages, &[name], &script).err().unwrap();
            let reason = format!("there is no module `{name}` to allow");
            assert!(error.contains(&reason), "{error}");
        }
    }

    #[test]
    fn a_native_module_needs_a_grant_before_it_is_opened() {
        let folder = tempfile::tempdir().unwrap();
        let pears = folder.path().join("pears");
        fs::create_dir(&pears).unwrap();
        fs::write(pears.join("native.luau"), "return nil").unwrap();
        fs::write(pears.join(neoc_module::files::library()), "no library").unwrap();
        for packages in [NONE, BOTH] {
            let script = "require('./pears/native')";
            let denied = "permission denied for module `pears`";
            check(packages, &[], folder.path(), script, Some(denied));
            let error = run(packages, &["pears"], folder.path(), script).unwrap_err();
            assert!(!error.contains("permission denied"), "{error}");
            assert!(error.contains(&neoc_module::files::library()), "{error}");
        }
    }
}
