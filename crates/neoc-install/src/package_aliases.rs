//! What a package calls the packages that it uses, and what Luau finds by those names.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use neoc_packages::luau_data;

use crate::{
    aliases::{Aliases, ConfigurationFile},
    archive::Files,
    layout::FROM_PROJECT,
    lock::Package,
    names::ReservedAliases,
    shown::start_of,
};

/// For the names in one package. Nobody reads more, and a package can have a million.
const MOST_WARNINGS: usize = 20;

/// A file with aliases, as a package gets installed with it.
pub struct Configuration<'a> {
    pub path: &'a str,
    file: ConfigurationFile,
    pub text: Cow<'a, str>,
}

/// The author of a package installs what it uses in the same way. Those aliases lead to folders that are not here, and
/// would hide the ones that neoc writes for the package, so they are left out, also of a `.LUAURC`, which some systems find by both
/// names. A broken file stays, and
/// Luau says so when it needs it. One that computes its aliases stays too, and Luau takes those before the ones of neoc.
pub fn configurations_without_aliases_of_author<'a>(
    files: &'a Files,
    reserved: &ReservedAliases,
) -> Vec<Configuration<'a>> {
    let mut configurations = Vec::new();
    for file in ConfigurationFile::ALL {
        for (path, text) in files.named(file.name()) {
            let without = |text: &str, packages| {
                file.replace_aliases(text, packages, &Aliases::new(), reserved)
            };
            // The author's packages are next to this file, or at the top of the repository.
            let mut changed = without(text, FROM_PROJECT);
            let depth = path.matches('/').count();
            if depth > 0 {
                let at_top = format!("{}{FROM_PROJECT}", "../".repeat(depth));
                changed = changed.and_then(|text| without(&text, &at_top));
            }
            configurations.push(Configuration {
                path,
                file,
                text: changed.map_or(text.into(), Cow::Owned),
            });
        }
    }
    configurations
}

/// A line for each name that a file of the package loads and that nothing explains. It is no error: whoever installs a package
/// cannot repair it, and may never need that file, such as a test.
///
/// Limit: only a package that gets installed now is read. One that is there already gets no new warning for a host that reserves
/// other names, but `require` still says which name it does not find.
pub fn warnings_for_names(
    package: &Package,
    files: &Files,
    configurations: &[Configuration<'_>],
    reserved: &ReservedAliases,
) -> Vec<String> {
    let declared: BTreeSet<_> = package
        .dependencies
        .keys()
        .map(|name| lower_case(name))
        .collect();
    let names_by_folder = names_by_folder(configurations);
    let mut unknown = BTreeSet::new();
    let mut warnings = Vec::new();
    for (path, text) in files.scripts() {
        let folders = folders_with_aliases_for(path);
        let configurations = folders.filter_map(|folder| names_by_folder.get(folder));
        let explained: Option<Vec<_>> = configurations.flatten().map(Option::as_ref).collect();
        let Some(explained) = explained else {
            // Luau may find anything there.
            continue;
        };
        for name in luau_data::required_names(text) {
            let key = lower_case(&name);
            let is_known = reserved.has(&name)
                || declared.contains(&key)
                || explained.iter().any(|names| names.contains(&key));
            if is_known || !unknown.insert(key) {
                continue;
            }
            // Ends here, because a package can have more names than fit into the memory.
            if warnings.len() == MOST_WARNINGS {
                warnings.push(format!(
                    "warning: `{}` loads more names that it does not explain",
                    package.source
                ));
                return warnings;
            }
            warnings.push(format!(
                "warning: {path} of `{}` loads `@{}`, but the package does not say what that is for every system, so neoc's `require` may not find it",
                package.source,
                start_of(&name)
            ));
        }
    }
    warnings
}

/// Luau does not tell upper from lower case in names. Of a long one, only the start counts here, because a package can have a name that
/// fills the memory several times once it is in a warning.
fn lower_case(name: &str) -> String {
    start_of(name).to_ascii_lowercase()
}

/// The names that the files with aliases in each folder explain. `None` for a file that neoc cannot read, such as one that computes
/// something: what that explains is not known.
fn names_by_folder<'a>(
    configurations: &'a [Configuration<'_>],
) -> BTreeMap<&'a Path, Vec<Option<BTreeSet<String>>>> {
    let mut names_by_folder: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for Configuration { path, file, text } in configurations {
        if Path::new(path).file_name() != Some(file.name().as_ref()) {
            // A warning is for every system, and only some find a `.LUAURC`. Whoever has one of those is warned too.
            continue;
        }
        let names = file.alias_names(text).ok();
        let names = names.map(|names| names.iter().map(|name| lower_case(name)).collect());
        let folder = Path::new(path).parent().unwrap_or(Path::new(""));
        names_by_folder.entry(folder).or_default().push(names);
    }
    names_by_folder
}

/// The folders in a package where Luau looks for the aliases of this file.
fn folders_with_aliases_for(script: &str) -> impl Iterator<Item = &Path> {
    let script = Path::new(script);
    let is_init = script.file_stem().is_some_and(|stem| stem == "init");
    // An `init.luau` is the module of its folder, so Luau starts around that.
    script.ancestors().skip(if is_init { 2 } else { 1 })
}
