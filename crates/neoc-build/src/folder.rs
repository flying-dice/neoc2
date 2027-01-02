//! Where the module goes.

use std::path::{Path, PathBuf};

use crate::project::Project;

/// The folder `neoc/PACKAGE` beside the library, such as `target/debug/neoc/shop`.
///
/// Cargo tells a build script neither the folder nor the full name of the profile. Only `OUT_DIR` has both in it:
///
/// - `BASE/[TARGET/]PROFILE/build/PACKAGE-HASH/out`, up to cargo 1.99.
/// - `BASE/[TARGET/]PROFILE/build/PACKAGE/HASH/out`, since then.
///
/// `BASE` is the folder for builds. What is built goes to the same place in `target`, which can be another one. Where the library is does not
/// come from this, so that stays right.
pub fn of_module(out: &Path, target: &str, project: &Project) -> Result<PathBuf, String> {
    let profile = of_profile(out)?;
    let base = of_all_builds(out, target)?;
    let built = match &project.build {
        Some(build) if build == base => &project.target,
        // `cargo build --target-dir` is for both, and cargo does not tell this script of it.
        _ => base,
    };
    let profile = profile.strip_prefix(base).unwrap_or(profile);
    Ok(built.join(profile).join("neoc").join(&project.package))
}

/// Where cargo builds for all profiles and targets: the `BASE` of [`of_module`].
pub fn of_all_builds<'a>(out: &'a Path, target: &str) -> Result<&'a Path, String> {
    let profile = of_profile(out)?;
    let around = profile.parent().unwrap_or(profile);
    let is_for_target = around.file_name().is_some_and(|name| name == target);
    Ok(around.parent().filter(|_| is_for_target).unwrap_or(around))
}

fn of_profile(out: &Path) -> Result<&Path, String> {
    let folders: Vec<_> = out.ancestors().collect();
    // The later one first, because the package can be called `build` too.
    let build = [3, 2].into_iter().filter_map(|depth| folders.get(depth));
    let mut build = build.filter(|folder| folder.file_name().is_some_and(|name| name == "build"));
    let profile = build.next().and_then(|build| build.parent());
    profile.ok_or_else(|| {
        format!(
            "this version of cargo has another layout of its folder `target`, which neoc-build does not know: {}",
            out.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINUX: &str = "x86_64-unknown-linux-gnu";

    fn of(out: &str, build: Option<&str>) -> Result<PathBuf, String> {
        let project = Project {
            package: "shop".into(),
            target: "/shop/target".into(),
            build: build.map(PathBuf::from),
            export: None,
        };
        of_module(Path::new(out), LINUX, &project)
    }

    #[test]
    fn it_is_beside_the_library() {
        for (out, expected) in [
            ("debug/build/shop-12/out", "debug"),
            ("debug/build/shop/12/out", "debug"),
            ("debug/build/build-12/out", "debug"),
            ("debug/build/build/12/out", "debug"),
            (
                "x86_64-unknown-linux-gnu/dist/build/shop/12/out",
                "x86_64-unknown-linux-gnu/dist",
            ),
        ] {
            let expected = format!("/shop/target/{expected}/neoc/shop");
            let same = of(&format!("/shop/target/{out}"), Some("/shop/target"));
            assert_eq!(same.as_deref(), Ok(Path::new(&expected)));
            let old_cargo = of(&format!("/shop/target/{out}"), None);
            assert_eq!(old_cargo.as_deref(), Ok(Path::new(&expected)));
            let elsewhere = of(&format!("/tmp/builds/{out}"), Some("/tmp/builds"));
            assert_eq!(elsewhere.as_deref(), Ok(Path::new(&expected)));
        }
        let chosen = of("/other/debug/build/shop/12/out", Some("/shop/target"));
        assert_eq!(chosen.as_deref(), Ok(Path::new("/other/debug/neoc/shop")));
        assert!(of("/shop/target/debug/units/shop/12/out", None).is_err());
    }
}
