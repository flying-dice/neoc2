//! The settings with which cargo compiles the crates of the project. They can change what a crate has, such as with `cfg(debug_assertions)`.

use std::path::Path;

use toml::{Table, Value};

/// The `[profile]` of the plan: what this build has, under the name of the built-in profile that the generator plans with. `manifest` is the
/// `Cargo.toml` of the workspace, which has all of them. Cargo finds those of its other settings itself.
pub fn of_build(manifest: &Table, out: &Path, is_release: bool) -> Table {
    let built_in = if is_release { "release" } else { "dev" };
    let name = match folder_of_profile(out) {
        None | Some("debug" | "release") => built_in,
        Some(name) => name,
    };
    let all = manifest.get("profile").and_then(Value::as_table);
    let declared = |name: &str| all.and_then(|all| all.get(name)).and_then(Value::as_table);
    if name != built_in && declared(name).is_none() {
        println!(
            "cargo::warning=the profile `{name}` is not in the Cargo.toml of the workspace, so the bindings are of `{built_in}`. \
             They can differ if a crate has other functions with its settings"
        );
    }

    // From this one to the one that all others build on.
    let mut chain = Vec::new();
    let mut next = Some(name);
    while let Some(name) = next {
        let profile = declared(name);
        chain.extend(profile);
        next = match profile.and_then(|profile| profile.get("inherits")) {
            // Cargo has refused a circle already.
            Some(inherited) => inherited.as_str(),
            None if name != built_in => Some(built_in),
            None => None,
        };
    }
    let mut settings = Table::new();
    for profile in chain.into_iter().rev() {
        merge(&mut settings, profile);
    }
    settings.remove("inherits");
    Table::from_iter([(built_in.to_owned(), Value::Table(settings))])
}

/// Cargo tells build scripts only which built-in profile theirs builds on. The name is in the path of `OUT_DIR`, as in `target/dist/build/pears-1f/out`.
fn folder_of_profile(out: &Path) -> Option<&str> {
    let build = out.ancestors().find(|folder| folder.ends_with("build"))?;
    build.parent()?.file_name()?.to_str()
}

fn merge(settings: &mut Table, others: &Table) {
    for (name, value) in others {
        match (settings.get_mut(name), value) {
            (Some(Value::Table(settings)), Value::Table(others)) => merge(settings, others),
            _ => {
                settings.insert(name.clone(), value.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::of_build;

    const MANIFEST: &str = "
        [profile.dev]
        opt-level = 1
        [profile.release]
        lto = true
        [profile.release.package.pears]
        opt-level = 2
        debug = true
        [profile.small]
        inherits = 'release'
        opt-level = 's'
        [profile.dist]
        inherits = 'small'
        lto = false
        package.pears.opt-level = 3
    ";

    #[test]
    fn a_profile_has_what_it_inherits() {
        for (out, is_release, expected) in [
            (
                "/p/target/debug/build/pears/1f/out",
                false,
                "dev.opt-level = 1",
            ),
            (
                "/p/target/dist/build/pears-1f/out",
                true,
                "[release]\nlto = false\nopt-level = 's'\n[release.package.pears]\nopt-level = 3\ndebug = true",
            ),
            (
                "/build/target/release/build/pears/1f/out",
                true,
                "[release]\nlto = true\n[release.package.pears]\nopt-level = 2\ndebug = true",
            ),
        ] {
            let found = of_build(&MANIFEST.parse().unwrap(), Path::new(out), is_release);
            assert_eq!(found, expected.parse().unwrap(), "{out}");
        }
    }
}
