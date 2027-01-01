//! Where `require` finds the files of a bundle. It never looks at the disk, whatever a script asks for.

use std::{
    io,
    path::{Component, Path, PathBuf},
};

use luau_vm::Files;

use super::{Bundle, Kind, name_of};

/// The folder of the program, as paths have it here. With a name, because an `init.luau` in it is the module of the folder.
const FOLDER: &str = "bundle";

/// The files of a program that is in one file. It has no native modules: what `require` finds is always Luau or data.
pub struct BundleFiles(Bundle);

impl BundleFiles {
    pub fn new(bundle: Bundle) -> Self {
        Self(bundle)
    }

    /// The path in the bundle for one of the paths here. `None` for one that is outside, or for the folder itself.
    pub(super) fn path_in_bundle(path: &Path) -> Option<String> {
        let names = path.strip_prefix(FOLDER).ok()?.iter();
        let names = names
            .map(|name| name.to_str())
            .collect::<Option<Vec<_>>>()?;
        (!names.is_empty()).then(|| names.join("/"))
    }
}

impl Files for BundleFiles {
    /// An alias for a whole path or for the home folder is for the disk of whoever made the bundle, so it leads to nothing.
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        if name.starts_with("~") {
            return None;
        }
        let mut path = PathBuf::from(FOLDER);
        for part in name.components() {
            match part {
                Component::Normal(name) => path.push(name),
                Component::CurDir => {}
                Component::ParentDir if path.pop() => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
            }
        }
        Some(path)
    }

    fn name(&self, file: &Path) -> PathBuf {
        Self::path_in_bundle(file).map_or_else(|| file.to_owned(), |path| name_of(&path).into())
    }

    fn real_path(&self, file: &Path) -> Option<PathBuf> {
        self.0.get(&Self::path_in_bundle(file)?)?;
        Some(file.to_owned())
    }

    fn is_directory(&self, path: &Path) -> bool {
        // Around the folder there is only the place that it is in.
        path.as_os_str().is_empty()
            || path == Path::new(FOLDER)
            || Self::path_in_bundle(path).is_some_and(|path| self.0.is_folder(&path))
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        let path = Self::path_in_bundle(file);
        match path.and_then(|path| self.0.get(&path)) {
            Some((Kind::Source, content)) => Ok(content.to_vec()),
            Some((Kind::Asset, content)) => Ok(as_luau(content)),
            None => Err(io::ErrorKind::NotFound.into()),
        }
    }

    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }

    fn has_bare_packages(&self) -> bool {
        true
    }

    /// As for the files on the disk.
    fn outermost_configuration_folder(&self, file: &Path) -> Option<PathBuf> {
        let mut folders = file.ancestors().skip(1);
        folders
            .find(|folder| neoc_packages::is_package(folder))
            .map(Path::to_owned)
    }
}

/// A module that returns these bytes as a text. Luau reads all others between quotes as they are.
fn as_luau(content: &[u8]) -> Vec<u8> {
    let mut source = b"return \"".to_vec();
    for byte in content {
        match byte {
            // Not `\0`, because a digit can follow.
            0 => source.extend(b"\\x00"),
            b'\n' => source.extend(b"\\n"),
            b'\r' => source.extend(b"\\r"),
            b'"' | b'\\' => source.extend([b'\\', *byte]),
            _ => source.push(*byte),
        }
    }
    source.push(b'"');
    source
}

#[cfg(test)]
mod tests {
    use luau_vm::{Everything, Vm};

    use super::*;
    use crate::bundle::File;

    /// Runs the first of these files, of which those with a `.luau` or `.luaurc` at the end are sources.
    fn run(files: &[(&str, &[u8])]) -> Result<(), String> {
        let files = files.iter().map(|&(path, content)| File {
            kind: if path.ends_with(".luau") || path.ends_with(".luaurc") {
                Kind::Source
            } else {
                Kind::Asset
            },
            path,
            content,
        });
        let bundle = Bundle::new(&Vec::from_iter(files)).unwrap();
        let mut vm = Vm::new().unwrap();
        let files = BundleFiles::new(bundle.clone());
        vm.add_require(files, &[], Everything).unwrap();
        let name = std::ffi::CString::new(format!("@{}", bundle.name_of_main())).unwrap();
        vm.run(&name, bundle.source_of_main())
    }

    #[test]
    fn every_byte_of_an_asset_arrives() {
        let bytes = Vec::from_iter((0..=255).chain(*b"\r\n0\\x00\"]]"));
        let script = b"
            local data = require('./bytes.bin')
            assert(#data == 256 + 10)
            for place = 1, 256 do assert(string.byte(data, place) == place - 1) end
            assert(string.sub(data, 257) == '\\r\\n0\\\\x00\"]]')
            assert(require('./empty') == '')
        ";
        let files: [(&str, &[u8]); 3] =
            [("main.luau", script), ("bytes.bin", &bytes), ("empty", b"")];
        assert_eq!(run(&files), Ok(()));
    }

    #[test]
    fn modules_and_aliases_work_as_on_the_disk() {
        let files: [(&str, &[u8]); 6] = [
            (
                "src/main.luau",
                b"assert(require('../fruit') + require('@shared/plums') + require('shared') == 7)",
            ),
            ("fruit/init.luau", b"return require('@self/pears')"),
            ("fruit/pears.luau", b"return 1"),
            (".luaurc", br#"{ "aliases": { "shared": "./lib" } }"#),
            ("lib/init.luau", b"return 2"),
            ("lib/plums.luau", b"return 4"),
        ];
        assert_eq!(run(&files), Ok(()));
        // The module of the folder itself, whose `@self` is that folder.
        let files: [(&str, &[u8]); 2] = [
            ("init.luau", b"assert(require('@self/pears') == 1)"),
            ("pears.luau", b"return 1"),
        ];
        assert_eq!(run(&files), Ok(()));
    }

    #[test]
    fn nothing_leads_to_the_disk() {
        let folder = tempfile::tempdir().unwrap();
        let outside = folder.path().join("secret.luau");
        std::fs::write(&outside, "return 'secret'").unwrap();
        let outside = outside.to_str().unwrap().replace('\\', "/");
        let aliases = format!(r#"{{ "aliases": {{ "whole": "{outside}", "home": "~" }} }}"#);
        for path in [
            "@whole",
            "@home/secret",
            "./secret",
            "../secret",
            "../../../../secret",
            "@self/../../secret",
            &outside,
        ] {
            let script = format!("require({path:?})");
            let files = [
                ("main.luau", script.as_bytes()),
                (".luaurc", aliases.as_bytes()),
            ];
            assert!(run(&files).is_err(), "{path}");
        }
    }
}
