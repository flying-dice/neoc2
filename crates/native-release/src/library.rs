//! How cargo makes a library, what it is, from its file, and what its functions take and give, from loading it.

use std::{
    collections::BTreeSet,
    env,
    error::Error as _,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use libloading::Library;
use neoc_module::{
    NeocFunction,
    interface::{DEEPEST_MODULE, ENTRY, Entry, Module, Text, flag, kind, v2},
    needs,
};
use object::{
    Architecture, Endianness, File, Object, ObjectKind, elf::DT_NEEDED, read::elf::ElfFile64,
};
use serde_json::Value;

/// What the functions of a library use of the interface. A `neoc` that lacks one of them refuses the library.
#[derive(Default)]
pub struct Uses {
    pub kinds: BTreeSet<u32>,
    pub flags: u32,
    /// Whether it has types of objects, which only the second interface has.
    pub has_objects: bool,
    pub functions_of_neoc: BTreeSet<&'static str>,
    /// The names of what a function needs for its flags and its result together.
    pub combined: BTreeSet<&'static str>,
}

impl Uses {
    /// Whether only a `neoc` with the second interface can load it: it has types of objects, or a function that takes any value,
    /// which can be an object.
    pub fn needs_v2(&self) -> bool {
        self.has_objects || self.kinds.contains(&kind::ANYTHING)
    }

    /// The names of all of it.
    pub fn needs(&self) -> Result<BTreeSet<String>, String> {
        let unnamed = |what| format!("this native-release has no name for its {what}");
        let mut names = &self.functions_of_neoc | &self.combined;
        for &kind in &self.kinds {
            names.extend(needs::of_kind(kind).ok_or_else(|| unnamed(format!("kind {kind}")))?);
        }
        let flags = self.flags;
        names.extend(needs::of_flags(flags).ok_or_else(|| unnamed(format!("flags {flags:#b}")))?);
        if self.has_objects {
            names.insert(needs::OBJECTS);
        }
        Ok(names.into_iter().map(str::to_owned).collect())
    }

    /// Notes which function of neoc this is, if it is one.
    ///
    /// # Safety
    /// The name must be that of a function of a library that is loaded.
    unsafe fn function_of_neoc(&mut self, name: &Text, flags: u32) -> Result<(), String> {
        if flags & flag::FROM_NEOC == 0 {
            return Ok(());
        }
        // SAFETY: as above, so the name is there.
        let name = String::from_utf8_lossy(unsafe { name.items() });
        let function = NeocFunction::from_name(&name);
        let function = function
            .ok_or_else(|| format!("this native-release knows no function `{name}` of neoc"))?;
        self.functions_of_neoc.insert(function.name());
        Ok(())
    }
}

/// Builds the library of the package in `folder`, and returns its path, which cargo says.
pub fn build(folder: &Path, arguments: &[impl AsRef<OsStr>]) -> Result<PathBuf, String> {
    let manifest = folder.join("Cargo.toml");
    let real = |path: &Path| fs::canonicalize(path).map_err(|error| crate::in_file(path, &error));
    let manifest = real(&manifest)?;
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.args([
        "build",
        "--locked",
        "--lib",
        "--message-format=json-render-diagnostics",
    ]);
    cargo
        .args(arguments)
        .current_dir(folder)
        .stderr(Stdio::inherit());
    let output = cargo
        .output()
        .map_err(|error| format!("cargo does not start: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo did not build the library: {}",
            output.status
        ));
    }
    let messages = output.stdout.split(|&byte| byte == b'\n');
    let messages = messages.filter_map(|line| serde_json::from_slice::<Value>(line).ok());
    // Not the library of a dependency.
    let of_package = messages.filter(|message| {
        let path = message["manifest_path"].as_str();
        let is_library = message["target"]["crate_types"]
            .as_array()
            .is_some_and(|types| types.iter().any(|of| of == "cdylib"));
        is_library && path.is_some_and(|path| real(Path::new(path)).as_ref() == Ok(&manifest))
    });
    let mut files = of_package.flat_map(|message| {
        let files = message["filenames"].as_array().cloned();
        files.unwrap_or_default()
    });
    let library = files.find_map(|file| {
        let file = PathBuf::from(file.as_str()?);
        let is_library = file.extension() == Some(env::consts::DLL_EXTENSION.as_ref());
        is_library.then_some(file)
    });
    library.ok_or_else(|| "cargo built no `cdylib` of the package".to_owned())
}

/// Refuses a library that the system cannot load as a native module. Returns the oldest glibc that loads it, for a
/// system with glibc.
///
/// Limits: the format stands for the system, so ELF passes for Linux and Mach-O for macOS. Only 64-bit libraries for
/// one processor pass.
pub fn check(content: &[u8], system: &str) -> Result<Option<String>, String> {
    let file = File::parse(content).map_err(|error| format!("it is no library: {error}"))?;
    let processor = match system.split('-').next() {
        Some("x86_64") => Architecture::X86_64,
        Some("aarch64") => Architecture::Aarch64,
        _ => return Err("neoc does not know the processor of this system".to_owned()),
    };
    let is_format = if system.contains("-linux-") {
        matches!(file, File::Elf64(_))
    } else if system.ends_with("-apple-darwin") {
        matches!(file, File::MachO64(_))
    } else if system.contains("-windows-") {
        matches!(file, File::Pe64(_))
    } else {
        return Err("neoc does not know the libraries of this system".to_owned());
    };
    if !is_format || file.kind() != ObjectKind::Dynamic {
        return Err("it is not a library of this system".to_owned());
    }
    if file.architecture() != processor {
        return Err(format!(
            "it is for the processor {:?}, not {processor:?}",
            file.architecture()
        ));
    }
    let glibc = match &file {
        File::Elf64(elf) => check_c_library(elf, system)?,
        _ => None,
    };
    let exports = file.exports().map_err(|error| error.to_string())?;
    let mut has_entry = false;
    for export in exports {
        let export = export.map_err(|error| error.to_string())?;
        // Mach-O puts a `_` before each name.
        let prefix: &[u8] = match file {
            File::MachO64(_) => b"_",
            _ => b"",
        };
        let name = export.name();
        let name = name.name().and_then(|name| name.strip_prefix(prefix));
        has_entry |= name == Some(ENTRY.as_bytes());
    }
    if !has_entry {
        return Err(format!("it has no symbol `{ENTRY}`"));
    }
    Ok(glibc)
}

/// Which C library it needs, by the libraries that it names. Returns the highest version of glibc that it asks for.
fn check_c_library(
    elf: &ElfFile64<'_, Endianness>,
    system: &str,
) -> Result<Option<String>, String> {
    let failed = |error: object::Error| error.to_string();
    let table = elf.elf_dynamic_table().map_err(failed)?;
    let needed = table.iter().filter(|entry| entry.tag == DT_NEEDED);
    let needed: Vec<_> = needed
        .filter_map(|entry| entry.string(table.strings()).ok())
        .collect();
    let is_glibc = needed.contains(&&b"libc.so.6"[..]);
    let is_musl = needed
        .iter()
        .any(|&name| name == b"libc.so" || name.starts_with(b"libc.musl-"));
    let found = match (is_glibc, is_musl) {
        (true, false) => "gnu",
        (false, true) => "musl",
        _ => return Err("it does not say which C library it needs".to_owned()),
    };
    if !system.ends_with(found) {
        return Err(format!("it needs the C library of `{found}`"));
    }
    if found != "gnu" {
        return Ok(None);
    }
    highest_glibc(elf).map_err(failed)
}

fn highest_glibc(elf: &ElfFile64<'_, Endianness>) -> object::Result<Option<String>> {
    let (endian, data) = (elf.endian(), elf.data());
    let sections = elf.elf_section_table();
    let Some((mut needs, link)) = sections.gnu_verneed(endian, data)? else {
        return Ok(None);
    };
    let strings = sections.strings(endian, data, link)?;
    let mut highest: Option<(Vec<u32>, &str)> = None;
    while let Some((_, mut versions)) = needs.next()? {
        while let Some(version) = versions.next()? {
            let name = version.name(endian, strings)?;
            let name = str::from_utf8(name).ok();
            let Some(number) = name.and_then(|name| name.strip_prefix("GLIBC_")) else {
                continue;
            };
            let parts: Result<Vec<u32>, _> = number.split('.').map(str::parse).collect();
            // Without names such as `GLIBC_PRIVATE`.
            if let Ok(parts) = parts
                && highest.as_ref().is_none_or(|(most, _)| parts > *most)
            {
                highest = Some((parts, number));
            }
        }
    }
    Ok(highest.map(|(_, number)| number.to_owned()))
}

/// What the functions use in both interfaces. It loads the library.
pub fn uses(path: &Path) -> Result<Uses, String> {
    let mut uses = Uses::default();
    // SAFETY: the caller has built the library, which keeps the promises of the interface, as `export!` does. It is
    // never unloaded.
    unsafe {
        let library = open(path).map_err(|error| reason(&error))?;
        let library = std::mem::ManuallyDrop::new(library);
        let entry = library
            .get::<Entry>(ENTRY)
            .map_err(|error| reason(&error))?;
        let module = entry().as_ref().ok_or("its module is null")?;
        first_interface(module, 1, &mut uses)?;
        if let Ok(entry) = library.get::<v2::Entry>(v2::ENTRY) {
            let second = entry().as_ref().ok_or("its module is null")?;
            second_interface(&second.module, 1, &mut uses)?;
            let types = second.types.items();
            uses.has_objects = !types.is_empty();
            for of in types {
                values(of.methods.items(), &mut uses)?;
            }
        }
    }
    Ok(uses)
}

/// What the system says, if it says something, as `neoc-disk` reports it.
fn reason(error: &libloading::Error) -> String {
    let reason = error.source();
    reason.map_or_else(|| error.to_string(), ToString::to_string)
}

/// As `neoc-disk` opens it, so that a library with a function that is missing is not recorded.
///
/// # Safety
/// Loading it runs its code.
#[cfg(unix)]
unsafe fn open(path: &Path) -> Result<Library, libloading::Error> {
    use libloading::os::unix::{self, RTLD_LOCAL, RTLD_NOW};

    // SAFETY: as above.
    unsafe { unix::Library::open(Some(path), RTLD_NOW | RTLD_LOCAL).map(Library::from) }
}

/// # Safety
/// Loading it runs its code.
#[cfg(windows)]
unsafe fn open(path: &Path) -> Result<Library, libloading::Error> {
    // SAFETY: as above.
    unsafe { Library::new(path) }
}

/// # Safety
/// The module must come from a library that is loaded.
unsafe fn first_interface(module: &Module, depth: usize, uses: &mut Uses) -> Result<(), String> {
    if depth > DEEPEST_MODULE {
        return Err("its modules are too deep".to_owned());
    }
    // SAFETY: as above, so the lists are there.
    unsafe {
        for function in module.functions.items() {
            uses.kinds.extend(function.parameters.items());
            let listed = kind::listed_count(function.result);
            uses.kinds.extend(function.parameters.behind(listed));
            uses.kinds.insert(function.result);
            uses.flags |= function.flags;
            uses.function_of_neoc(&function.name, function.flags)?;
        }
        for inner in module.modules.items() {
            first_interface(inner, depth + 1, uses)?;
        }
    }
    Ok(())
}

/// # Safety
/// As for [`first_interface`].
unsafe fn second_interface(
    module: &v2::Module,
    depth: usize,
    uses: &mut Uses,
) -> Result<(), String> {
    if depth > DEEPEST_MODULE {
        return Err("its modules are too deep".to_owned());
    }
    // SAFETY: as above.
    unsafe {
        values(module.functions.items(), uses)?;
        for inner in module.modules.items() {
            second_interface(inner, depth + 1, uses)?;
        }
    }
    Ok(())
}

/// # Safety
/// As for [`first_interface`].
unsafe fn values(functions: &[v2::Function], uses: &mut Uses) -> Result<(), String> {
    for function in functions {
        // SAFETY: as above.
        let parameters = unsafe { function.parameters.items() };
        let listed = kind::listed_count(function.result.kind);
        // SAFETY: as above, the kinds of a listed result follow the parameters.
        let listed = unsafe { function.parameters.behind(listed) };
        let all = parameters.iter().chain(listed);
        uses.kinds.extend(all.map(|value| value.kind));
        let in_results = listed
            .iter()
            .filter_map(|value| needs::of_listed(value.kind));
        uses.combined.extend(in_results);
        uses.kinds.insert(function.result.kind);
        uses.flags |= function.flags;
        uses.combined
            .extend(needs::of_both(function.flags, function.result.kind));
        // SAFETY: as above.
        unsafe { uses.function_of_neoc(&function.name, function.flags)? };
    }
    Ok(())
}
