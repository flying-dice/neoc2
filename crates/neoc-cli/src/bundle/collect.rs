//! Collects the files of a program for a bundle, and finds out before it is shipped whether all that it needs is in there.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    io::Read,
    path::{self, Path, PathBuf},
};

use neoc_disk::{Disk, NativeOrigins, StartDirectory};
use neoc_packages::{
    allow_list, is_package,
    luau_data::{self, Require, requires},
};

use super::{
    Bundle, BundleFiles, File, Kind, MAX_FILE_SIZE, MAX_FILES, MAX_SIZE, SUFFIX_OF_ASSET,
    check_path, name_of,
    resolver::{ProjectFiles, Resolver, expect_not_native},
};

/// What is to come into a bundle. The paths are as the user has written them.
#[derive(Debug, Default, PartialEq)]
pub struct Program {
    /// The script that runs.
    pub script: PathBuf,
    /// The folder that all files are in. Without one, it is that of the project, or of the script.
    pub root: Option<PathBuf>,
    /// Luau files that no `require` names as a constant.
    pub includes: Vec<PathBuf>,
    /// Files with data, and folders of them.
    pub assets: Vec<PathBuf>,
}

pub struct Collected {
    pub bundle: Bundle,
    /// The files that it was made from.
    pub inputs: BTreeSet<PathBuf>,
    /// What the user should know about it.
    pub notes: Vec<String>,
}

/// A `require` that leads to another file of the program.
struct Link {
    from: String,
    line: usize,
    path: String,
    to: String,
}

struct Collector {
    /// Without links, like all paths here.
    root: PathBuf,
    resolver: Resolver,
    /// By the paths that they get in the bundle.
    sources: BTreeMap<String, Vec<u8>>,
    assets: BTreeMap<String, Vec<u8>>,
    inputs: BTreeSet<PathBuf>,
    /// Of all files.
    size: usize,
    links: Vec<Link>,
    /// The Luau files that are still to be read.
    waiting: VecDeque<PathBuf>,
    /// Where only the running program knows what it loads.
    unknown: Vec<String>,
    /// Whether one of those could use an alias from around the root.
    can_need_outside: bool,
    problems: Vec<String>,
}

/// The error has a line for each thing that keeps the program from running elsewhere.
pub fn collect(program: &Program) -> Result<Collected, String> {
    let script = located(&program.script)?;
    let root = match &program.root {
        Some(root) => fs::canonicalize(root).map_err(|error| failed(root, error))?,
        None => root_of(&script),
    };
    let mut notes = Vec::new();
    let mut assets = BTreeSet::new();
    for asset in &program.assets {
        assets.extend(files_in(located(asset)?, &mut notes)?);
    }
    let start_directory = StartDirectory::of_process();
    let files = ProjectFiles {
        disk: Disk::new(start_directory, NativeOrigins::default()).with_bare_packages(),
        assets: assets.iter().map(|asset| module_of(asset)).collect(),
    };
    let mut waiting = VecDeque::from([script.clone()]);
    let mut problems = Vec::new();
    for include in &program.includes {
        let file = located_source(include)?;
        // No `require` leads here that would find this out.
        match expect_not_native(&files, &file) {
            Ok(()) => waiting.push_back(file),
            Err(problem) => problems.push(failed(include, problem)),
        }
    }
    let mut collector = Collector {
        root,
        resolver: Resolver::new(files)?,
        sources: BTreeMap::new(),
        assets: BTreeMap::new(),
        inputs: BTreeSet::new(),
        size: 0,
        links: Vec::new(),
        waiting,
        unknown: Vec::new(),
        can_need_outside: false,
        problems,
    };
    for asset in &assets {
        collector.add_asset(asset)?;
    }
    while let Some(file) = collector.waiting.pop_front() {
        collector.add_source(&file)?;
    }
    let has_named_files = !program.includes.is_empty() || !program.assets.is_empty();
    for place in &collector.unknown {
        let what = format!("{place}: only the running program knows what this `require` loads");
        if has_named_files {
            notes.push(format!("{what}. It finds only what is in here"));
        } else {
            collector.problems.push(format!(
                "{what}. Write it as `require(\"./name\")`, or name Luau files with --include and data with --asset"
            ));
        }
    }
    collector.expect_no_problems()?;
    for file in collector.configurations_outside() {
        notes.push(format!(
            "left out {}, so a computed `require` cannot use its aliases. --root can name a folder that has it",
            file.display()
        ));
    }
    let main = collector.path_in_bundle(&script)?;
    let bundle = collector.bundle(&main)?;
    collector.check_links(&bundle)?;
    Ok(Collected {
        bundle,
        inputs: collector.inputs,
        notes,
    })
}

impl Collector {
    fn add_asset(&mut self, file: &Path) -> Result<(), String> {
        let path = self.path_in_bundle(file)?;
        let name = file.file_name().unwrap_or_default();
        // `require` would take the module for that of the folder, or for a configuration.
        if ["init", ".config"]
            .iter()
            .any(|taken| name.eq_ignore_ascii_case(taken))
        {
            return Err(format!("{path}: data cannot have this name, rename it"));
        }
        let module = module_of(file);
        if fs::symlink_metadata(&module).is_ok() {
            return Err(format!(
                "{path}: `require` could mean this or {}, rename one of them",
                module.display()
            ));
        }
        let content = self.read(file)?;
        self.assets.insert(path, content);
        Ok(())
    }

    /// Adds the file with all configurations that it needs, and has the files that it loads wait for their turn. What is wrong
    /// with the program goes to the problems, so that the user gets all of them at once.
    fn add_source(&mut self, file: &Path) -> Result<(), String> {
        let path = self.path_in_bundle(file)?;
        if self.sources.contains_key(&path) {
            return Ok(());
        }
        let mut source = self.read(file)?;
        remove_line_for_unix(&mut source);
        if let Err(problem) = self.follow(file, &path, &source) {
            self.problems.push(problem);
        }
        self.sources.insert(path, source);
        Ok(())
    }

    fn follow(&mut self, file: &Path, path: &str, source: &[u8]) -> Result<(), String> {
        self.resolver.check(path, source)?;
        let requires = luau_vm::global_requires(source)
            .and_then(|places| requires(source, &places))
            .map_err(|problem| format!("{path}: {problem}"))?;
        // What is computed can be any alias.
        if requires.iter().any(|require| require.path.is_none()) {
            self.can_need_outside = self.can_need_outside || !self.is_in_inner_package(file);
            let found = self.resolver.configurations(file, &self.root);
            found
                .and_then(|found| self.add_configurations(found))
                .map_err(|problem| format!("{path}: {problem}"))?;
        }
        for Require {
            line,
            path: required,
        } in requires
        {
            let Some(required) = required else {
                self.unknown.push(format!("{path}:{line}"));
                continue;
            };
            match self.follow_require(file, &required) {
                Ok(to) => self.links.push(Link {
                    from: path.to_owned(),
                    line,
                    path: required,
                    to,
                }),
                Err(problem) => {
                    let problem = format!("{path}:{line}: require(\"{required}\"): {problem}");
                    self.problems.push(problem);
                }
            }
        }
        Ok(())
    }

    /// Whether the file is in a package that is in the root. Its `require` reads no configuration around that.
    fn is_in_inner_package(&self, file: &Path) -> bool {
        let folders = file.ancestors().skip(1);
        folders
            .take_while(|folder| folder.starts_with(&self.root))
            .any(is_package)
    }

    /// The configurations around the root that a computed `require` would read on the disk. They are not opened, because a
    /// `.config.luau` is a program.
    fn configurations_outside(&self) -> Vec<PathBuf> {
        let mut found = Vec::new();
        if !self.can_need_outside {
            return found;
        }
        for folder in self.root.ancestors().skip(1) {
            let files = [".luaurc", ".config.luau"].map(|name| folder.join(name));
            found.extend(files.into_iter().filter(|file| file.is_file()));
            if is_package(folder) {
                break;
            }
        }
        found
    }

    /// The path in the bundle of the module that the file gets.
    fn follow_require(&mut self, file: &Path, required: &str) -> Result<String, String> {
        let found = self.resolver.resolve(file, required)?;
        self.add_configurations(found.configurations)?;
        let to = self.path_in_bundle(&found.file)?;
        let is_asset = to
            .strip_suffix(SUFFIX_OF_ASSET)
            .is_some_and(|asset| self.assets.contains_key(asset));
        if !is_asset {
            self.waiting.push_back(found.file);
        }
        Ok(to)
    }

    fn add_configurations(&mut self, found: BTreeMap<PathBuf, Vec<u8>>) -> Result<(), String> {
        for (file, content) in found {
            let path = self.path_in_bundle(&file)?;
            if !self.sources.contains_key(&path) {
                self.count(&path, content.len())?;
                self.sources.insert(path, content);
                self.inputs.insert(file);
            }
        }
        Ok(())
    }

    fn path_in_bundle(&self, file: &Path) -> Result<String, String> {
        let path = file.strip_prefix(&self.root).map_err(|_| {
            format!(
                "{} is outside of {}, the folder of the program. --root can name one that has both",
                file.display(),
                self.root.display()
            )
        })?;
        let names = path.iter().map(|name| name.to_str());
        let names = names.collect::<Option<Vec<_>>>();
        let path = names.ok_or_else(|| format!("{}: its path is not UTF-8", file.display()))?;
        let path = path.join("/");
        check_path(&path)?;
        Ok(path)
    }

    fn read(&mut self, file: &Path) -> Result<Vec<u8>, String> {
        let mut content = Vec::new();
        let opened = fs::File::open(file).map_err(|error| failed(file, error))?;
        opened
            .take(MAX_FILE_SIZE as u64 + 1)
            .read_to_end(&mut content)
            .map_err(|error| failed(file, error))?;
        self.count(&file.display().to_string(), content.len())?;
        self.inputs.insert(file.to_owned());
        Ok(content)
    }

    /// Stops before the files fill the memory. [`Bundle::parse`] has the last word.
    fn count(&mut self, file: &str, size: usize) -> Result<(), String> {
        if size > MAX_FILE_SIZE {
            return Err(format!("{file}: it is larger than {MAX_FILE_SIZE} bytes"));
        }
        self.size += size;
        if self.size > MAX_SIZE || self.inputs.len() >= MAX_FILES {
            return Err(format!(
                "{file}: the program has more than {MAX_FILES} files or {MAX_SIZE} bytes"
            ));
        }
        Ok(())
    }

    fn expect_no_problems(&self) -> Result<(), String> {
        if self.problems.is_empty() {
            return Ok(());
        }
        Err(self.problems.join("\n"))
    }

    /// The same files always give the same bundle.
    fn bundle(&self, main: &str) -> Result<Bundle, String> {
        let (first, others): (Vec<_>, Vec<_>) =
            self.sources.iter().partition(|(path, _)| *path == main);
        let sources = first.into_iter().chain(others);
        let sources = sources.map(|entry| file_of(Kind::Source, entry));
        let assets = self.assets.iter();
        let assets = assets.map(|entry| file_of(Kind::Asset, entry));
        Bundle::new(&Vec::from_iter(sources.chain(assets)))
    }

    /// Whether each `require` finds the same file in the bundle, where the disk is out of reach. An alias for a whole path, for one, leads nowhere there.
    fn check_links(&mut self, bundle: &Bundle) -> Result<(), String> {
        let mut resolver = Resolver::new(BundleFiles::new(bundle.clone()))?;
        for Link {
            from,
            line,
            path,
            to,
        } in &self.links
        {
            let problem = match resolver.resolve(Path::new(&name_of(from)), path) {
                Ok(found) if BundleFiles::path_in_bundle(&found.file).as_ref() == Some(to) => {
                    continue;
                }
                Ok(_) => "it leads to another file".to_owned(),
                Err(problem) => problem,
            };
            self.problems.push(format!(
                "{from}:{line}: require(\"{path}\") works here, but not in a bundle: {problem}"
            ));
        }
        self.expect_no_problems()
    }
}

fn file_of<'a>(kind: Kind, (path, content): (&'a String, &'a Vec<u8>)) -> File<'a> {
    File {
        kind,
        path,
        content,
    }
}

/// What `require` finds data by.
fn module_of(asset: &Path) -> PathBuf {
    let mut module = asset.as_os_str().to_owned();
    module.push(SUFFIX_OF_ASSET);
    module.into()
}

/// A line such as `#!/usr/bin/env lute` is for the system, and Luau cannot compile it. It does not come into the bundle, but its end stays, so
/// that all others keep their numbers.
fn remove_line_for_unix(source: &mut Vec<u8>) {
    if source.starts_with(b"#!") {
        let end = source.iter().position(|byte| *byte == b'\n');
        source.drain(..end.unwrap_or(source.len()));
    }
}

fn failed(file: &Path, error: impl std::fmt::Display) -> String {
    format!("{}: {error}", file.display())
}

/// The nearest folder around the script that is a project, or else the folder of the script.
fn root_of(script: &Path) -> PathBuf {
    let folder = script.parent().unwrap_or(script);
    let is_project = |folder: &&Path| {
        [luau_data::FILE, allow_list::FILE]
            .iter()
            .any(|file| folder.join(file).is_file())
    };
    let project = folder.ancestors().find(is_project);
    project.unwrap_or(folder).to_owned()
}

/// The whole path of what the user has named. The folders around it can be links, but not the thing itself.
fn located(named: &Path) -> Result<PathBuf, String> {
    let path = path::absolute(named).map_err(|error| failed(named, error))?;
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(failed(named, "it is no file"));
    };
    let folder = fs::canonicalize(folder).map_err(|error| failed(named, error))?;
    let path = folder.join(name);
    let real_path = fs::canonicalize(&path).map_err(|error| failed(named, error))?;
    if real_path != path {
        return Err(failed(
            named,
            format_args!(
                "it is a link, or has another name in upper and lower case: {}",
                real_path.display()
            ),
        ));
    }
    Ok(path)
}

fn located_source(named: &Path) -> Result<PathBuf, String> {
    let is_luau = |suffix: &std::ffi::OsStr| suffix == "luau" || suffix == "lua";
    if !named.extension().is_some_and(is_luau) {
        return Err(failed(
            named,
            "--include is for Luau files, and --asset for all others",
        ));
    }
    located(named)
}

/// The file itself, or all files in the folder. What starts with a dot is left out of a folder, because people do not see it there and it can have
/// secrets, such as `.env`. The notes say so.
fn files_in(start: PathBuf, notes: &mut Vec<String>) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    let mut waiting = vec![start];
    while let Some(path) = waiting.pop() {
        let found = fs::symlink_metadata(&path).map_err(|error| failed(&path, error))?;
        if found.is_file() {
            files.push(path);
            continue;
        }
        if !found.is_dir() {
            return Err(failed(
                &path,
                "only files and folders can be data, and no links",
            ));
        }
        for entry in fs::read_dir(&path).map_err(|error| failed(&path, error))? {
            let entry = entry.map_err(|error| failed(&path, error))?;
            if entry.file_name().as_encoded_bytes().starts_with(b".") {
                notes.push(format!("left out {}", entry.path().display()));
            } else {
                waiting.push(entry.path());
            }
            if files.len() + waiting.len() + notes.len() > MAX_FILES {
                return Err(failed(&path, format_args!("more than {MAX_FILES} files")));
            }
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn folder(files: &[(&str, &str)]) -> TempDir {
        let folder = TempDir::new().unwrap();
        for (path, content) in files {
            let path = folder.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        folder
    }

    fn program(folder: &TempDir) -> Program {
        Program {
            script: folder.path().join("main.luau"),
            ..Program::default()
        }
    }

    fn problem(program: &Program) -> String {
        collect(program).err().unwrap()
    }

    #[test]
    fn only_what_the_program_loads_comes_in() {
        let folder = folder(&[
            (
                "main.luau",
                "require('./a') require('@b') require('./data/c.json')",
            ),
            ("a.luau", "return require('./main')"),
            ("lib/b.lua", "return 1"),
            (".luaurc", r#"{ "aliases": { "b": "./lib/b" } }"#),
            ("data/c.json", "{}"),
            ("data/.env", "secret"),
            ("unused.luau", "local = 1"),
        ]);
        let mut program = program(&folder);
        program.assets.push(folder.path().join("data"));
        let collected = collect(&program).unwrap();
        let expected = [
            "  file    .luaurc, 33 bytes",
            "  file    a.luau, 24 bytes",
            "  asset   data/c.json, 2 bytes",
            "  file    lib/b.lua, 8 bytes",
            "  script  main.luau, 53 bytes",
        ];
        assert_eq!(collected.bundle.lines(), expected);
        assert_eq!(collected.inputs.len(), 5);
        assert!(collected.notes[0].ends_with(".env"));
        let again = collect(&program).unwrap();
        assert_eq!(collected.bundle.bytes(), again.bundle.bytes());
        // Nobody learns where it was made.
        let bytes = collected.bundle.bytes();
        let place = folder.path().file_name().unwrap().as_encoded_bytes();
        assert!(!bytes.windows(place.len()).any(|part| part == place));
    }

    #[test]
    fn all_problems_are_told_at_once() {
        let folder = folder(&[
            (
                "main.luau",
                "require('./gone')\nrequire('./broken')\nlocal f = require\nrequire('./pears/native')",
            ),
            ("broken.luau", "\nlocal = 1"),
            ("pears/native.luau", "return nil"),
        ]);
        let library = neoc_module::files::library();
        fs::write(folder.path().join("pears").join(library), "").unwrap();
        let problem = problem(&program(&folder));
        for expected in [
            "main.luau:1: require(\"./gone\"): error requiring module \"./gone\": could not resolve child component \"gone\"",
            "broken.luau:2: Expected identifier",
            "main.luau:3: only the running program knows",
            "main.luau:4: require(\"./pears/native\"): `pears` is a native module",
        ] {
            assert!(problem.contains(expected), "{problem}\nnot {expected}");
        }
        assert_eq!(problem.lines().count(), 4, "{problem}");
    }

    #[test]
    fn only_the_global_require_counts() {
        let main = "do
    local function require(name) return name end
    require('./gone')
    pcall(require, './gone')
end
local shop = { require = print }
shop.require('./gone')
local function call(require) return require('./gone') end
assert(require('./a') == 1)
";
        let folder = folder(&[("main.luau", main), ("a.luau", "return 1")]);
        let collected = collect(&program(&folder)).unwrap();
        assert_eq!(collected.bundle.lines().len(), 2);
        assert!(collected.bundle.get("a.luau").is_some());
        let main = format!("{main}pcall(require, './a')");
        fs::write(folder.path().join("main.luau"), main).unwrap();
        let problem = problem(&program(&folder));
        assert!(problem.starts_with("main.luau:10: only"), "{problem}");
        assert_eq!(problem.lines().count(), 1, "{problem}");
    }

    #[test]
    fn a_name_that_is_computed_needs_includes() {
        let folder = folder(&[
            ("main.luau", "pcall(require, './plugin')"),
            ("plugin.luau", "return require('./part')"),
            ("part.luau", "return 1"),
        ]);
        let mut program = program(&folder);
        assert!(problem(&program).contains("--include"));
        program.includes.push(folder.path().join("plugin.luau"));
        let collected = collect(&program).unwrap();
        assert_eq!(collected.bundle.lines().len(), 3);
        assert!(collected.notes[0].starts_with("main.luau:1: "));
        program.includes.push(folder.path().join("data.json"));
        assert!(problem(&program).contains("--asset"));
    }

    /// Runs it where only the bundle is in reach.
    fn run(bundle: &Bundle) -> Result<(), String> {
        let mut vm = luau_vm::Vm::new()?;
        let files = BundleFiles::new(bundle.clone());
        vm.add_require(files, &[], luau_vm::Everything)?;
        let name = std::ffi::CString::new(format!("@{}", bundle.name_of_main())).unwrap();
        vm.run(&name, bundle.source_of_main())
    }

    #[test]
    fn a_name_that_is_computed_can_be_an_alias() {
        let folder = folder(&[
            (".luaurc", r#"{ "aliases": { "outside": "./outside" } }"#),
            (
                "shop/src/main.luau",
                "local name = '@plugin' assert(require(name) == 1)",
            ),
            ("shop/.luaurc", r#"{ "aliases": { "plugin": "./plugin" } }"#),
            ("shop/plugin.luau", "return 1"),
            ("shop/other/.luaurc", "{}"),
        ]);
        let program = Program {
            script: folder.path().join("shop/src/main.luau"),
            root: Some(folder.path().join("shop")),
            includes: vec![folder.path().join("shop/plugin.luau")],
            ..Program::default()
        };
        let bundle = collect(&program).unwrap().bundle;
        assert_eq!(run(&bundle), Ok(()));
        // Only the configuration that the script can reach, and none from outside of the program.
        assert!(bundle.get(".luaurc").is_some());
        assert_eq!(bundle.lines().len(), 3);
    }

    #[test]
    fn a_name_that_is_computed_can_be_data() {
        let folder = folder(&[
            (
                "main.luau",
                "local name = 'one' assert(require('./data/' .. name .. '.json') == '{}')",
            ),
            ("data/one.json", "{}"),
        ]);
        let mut program = program(&folder);
        assert!(problem(&program).contains("data with --asset"));
        program.assets.push(folder.path().join("data"));
        let collected = collect(&program).unwrap();
        assert!(collected.notes[0].starts_with("main.luau:1: "));
        assert_eq!(run(&collected.bundle), Ok(()));
    }

    #[test]
    fn a_configuration_around_the_root_is_told_and_does_not_run() {
        const PACKAGE: &str = "neoc_packages/github.com/example/pears@v1.2.0";

        let in_package = format!("src/{PACKAGE}/init.luau");
        let folder = folder(&[
            (".config.luau", "error('it ran')"),
            ("src/main.luau", "pcall(require, '@plugin')"),
            ("src/constant.luau", "require('./plugin')"),
            ("src/plugin.luau", "return 1"),
            (in_package.as_str(), "pcall(require, '@plugin')"),
        ]);
        let top = fs::canonicalize(folder.path()).unwrap();
        let outside = top.join(".config.luau").display().to_string();
        let notes_about_it = |script: &str| {
            let program = Program {
                script: folder.path().join(script),
                root: Some(folder.path().join("src")),
                includes: vec![folder.path().join("src/plugin.luau")],
                ..Program::default()
            };
            let notes = collect(&program).unwrap().notes.into_iter();
            Vec::from_iter(notes.filter(|note| note.contains(&outside)))
        };
        let notes = notes_about_it("src/main.luau");
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("--root"), "{notes:?}");
        // These do not read it on the disk either.
        for script in ["src/constant.luau", in_package.as_str()] {
            assert!(notes_about_it(script).is_empty(), "{script}");
        }
    }

    #[test]
    fn a_source_that_is_not_utf_8_keeps_its_bytes() {
        let folder = folder(&[("a.luau", "return 1")]);
        let main = b"-- \xe4\nassert(require('./a') == 1 and #'\xff' == 1)";
        fs::write(folder.path().join("main.luau"), main).unwrap();
        let bundle = collect(&program(&folder)).unwrap().bundle;
        assert_eq!(bundle.source_of_main(), main);
        assert!(bundle.get("a.luau").is_some());
        assert_eq!(run(&bundle), Ok(()));
    }

    #[test]
    fn a_first_line_for_unix_is_left_out() {
        let folder = folder(&[
            (
                "main.luau",
                "#!/usr/bin/env lute\nassert(require('./a') == 2)",
            ),
            // The quote would be a text without an end.
            ("a.luau", "#!/home/o'neil/lute\nreturn debug.info(1, 'l')"),
        ]);
        let collected = collect(&program(&folder)).unwrap();
        assert_eq!(run(&collected.bundle), Ok(()));
        fs::write(folder.path().join("a.luau"), "#!/bin/lute\nlocal = 1").unwrap();
        let problem = problem(&program(&folder));
        assert!(problem.contains("a.luau:2: "), "{problem}");
    }

    #[test]
    fn a_native_module_cannot_be_included() {
        let folder = folder(&[
            ("main.luau", "pcall(require, './pears/native')"),
            ("pears/native.luau", "return nil"),
        ]);
        let mut program = program(&folder);
        program
            .includes
            .push(folder.path().join("pears/native.luau"));
        // Without a library it is a file as any other.
        assert!(collect(&program).is_ok());
        let library = neoc_module::files::library();
        fs::write(folder.path().join("pears").join(library), "").unwrap();
        let problem = problem(&program);
        assert!(problem.contains("`pears` is a native module"), "{problem}");
    }

    #[test]
    fn nothing_from_outside_of_the_folder_comes_in() {
        let folder = folder(&[
            ("shop/main.luau", "require('../shared')"),
            ("shared.luau", "return 1"),
        ]);
        let mut program = Program {
            script: folder.path().join("shop/main.luau"),
            ..Program::default()
        };
        assert!(problem(&program).contains("--root"));
        program.root = Some(folder.path().to_owned());
        let collected = collect(&program).unwrap();
        assert_eq!(collected.bundle.name_of_main(), "./shop/main.luau");
        // A project is such a folder too.
        program.root = None;
        fs::write(folder.path().join("neoc.json"), "{}").unwrap();
        assert!(collect(&program).is_ok());
        program.root = Some(folder.path().join("shop"));
        program.assets.push(folder.path().join("shared.luau"));
        assert!(problem(&program).contains("is outside of"));
    }

    /// It works on the disk, but the recipient does not have that.
    #[test]
    fn an_alias_for_a_whole_path_is_a_problem() {
        let folder = folder(&[
            ("main.luau", "require('@lib/a')"),
            ("lib/a.luau", "return 1"),
        ]);
        let lib = fs::canonicalize(folder.path().join("lib")).unwrap();
        let lib = lib.to_str().unwrap().replace('\\', "\\\\");
        let aliases = format!(r#"{{ "aliases": {{ "lib": "{lib}" }} }}"#);
        fs::write(folder.path().join(".luaurc"), aliases).unwrap();
        let problem = problem(&program(&folder));
        assert!(problem.contains("main.luau:1: "), "{problem}");
    }

    #[test]
    fn data_cannot_take_the_place_of_something_else() {
        for (name, other) in [
            ("init", "other"),
            (".config", "other"),
            ("a.json", "a.json.luau"),
        ] {
            let folder = folder(&[("main.luau", ""), (name, ""), (other, "")]);
            let mut program = program(&folder);
            program.assets.push(folder.path().join(name));
            assert!(problem(&program).contains("rename"), "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_are_refused() {
        use std::os::unix::fs::symlink;

        let folder = folder(&[
            ("main.luau", "require('./link')"),
            ("real.luau", "return 1"),
            ("data/real.json", ""),
        ]);
        let at = |path: &str| folder.path().join(path);
        symlink(at("real.luau"), at("link.luau")).unwrap();
        assert!(problem(&program(&folder)).contains("is a link"));
        fs::write(at("main.luau"), "").unwrap();
        symlink("/etc/passwd", at("data/link")).unwrap();
        for asset in ["data", "data/link"] {
            let mut program = program(&folder);
            program.assets.push(at(asset));
            assert!(problem(&program).contains("link"), "{asset}");
        }
        let mut program = program(&folder);
        program.script = at("link.luau");
        assert!(problem(&program).contains("is a link"));
    }

    #[test]
    fn a_file_that_is_too_large_is_refused() {
        let folder = folder(&[("main.luau", ""), ("large", "")]);
        let large = folder.path().join("large");
        let opened = fs::File::options().write(true).open(&large).unwrap();
        opened.set_len(MAX_FILE_SIZE as u64 + 1).unwrap();
        let mut program = program(&folder);
        program.assets.push(large);
        assert!(problem(&program).contains("is larger than"));
    }
}
