//! Makes a release on GitHub with the program `gh`, which has the user's account. neoc never sees or keeps that.
//!
//! Both the tag and the release are on github.com, also if the user has a mirror for downloads or another server for `gh`.

use std::{
    path::PathBuf,
    process::{Command, Stdio},
};

use super::check::Checked;
use crate::{
    Error,
    archive::Files,
    github::{GITHUB_HOST, GitHub},
    release::Release,
    shown::{end_of_path, list_of},
    web::Web,
};

#[cfg(test)]
#[path = "../../tests/features/github.rs"]
#[allow(dead_code, reason = "the scenarios use all of it")]
mod local;

/// An installation takes the files of the package from the tag, and not from the release. So they must be those that were checked.
pub fn check_tag(release: &Release, checked: &Checked) -> Result<(), Error> {
    check_tag_on(&GitHub::public(&Web::new()), release, checked)
}

fn check_tag_on(github: &GitHub, release: &Release, checked: &Checked) -> Result<(), Error> {
    let archive = github.archive(release)?;
    let tagged = Files::unpack(&archive[..]).map_err(|error| format!("`{release}`: {error}"))?;
    let differences = checked.files.differences(&tagged);
    if differences.is_empty() {
        return Ok(());
    }
    let names: Vec<_> = differences
        .into_iter()
        .map(|path| format!("`{}`", end_of_path(path)))
        .collect();
    Err(format!(
        "the tag `{}` does not have the same files as the package: {}. Publish from a clean checkout of the tag",
        release.tag(),
        list_of(&names)
    ))
}

/// Makes the release with these files. `gh` fails if there is one already, or no such tag.
pub fn create(release: &Release, files: &[PathBuf]) -> Result<(), Error> {
    create_with(Command::new("gh"), release, files)
}

fn create_with(mut gh: Command, release: &Release, files: &[PathBuf]) -> Result<(), Error> {
    let tag = release.tag();
    gh.args(["release", "create", &tag])
        .args(files)
        .args(["--repo", &format!("{GITHUB_HOST}/{}", release.repository)])
        .args(["--verify-tag", "--title", &tag])
        .args(["--notes", &format!("Install with `neoc install {release}`")]);
    if !release.version.pre.is_empty() {
        gh.arg("--prerelease");
    }
    // The server is named above.
    gh.env_remove("GH_HOST");
    // It asks nothing, as the command line promises.
    gh.env("GH_PROMPT_DISABLED", "1").stdin(Stdio::null());
    let status = gh
        .status()
        .map_err(|error| format!("`gh`, the command line of GitHub, does not start: {error}"))?;
    if !status.success() {
        return Err(format!("`gh` made no release: {status}"));
    }
    Ok(())
}

/// Nothing here leaves this computer.
#[cfg(test)]
mod tests {
    use std::fs;

    use neoc_module::needs;
    use neoc_packages::installer::NEOC_ALIASES;
    use tempfile::TempDir;

    use super::*;
    use crate::{names::ReservedAliases, package::Host};

    const FILES: [(&str, &str); 2] = [
        ("init.luau", "return 3\n"),
        (
            "loom.config.luau",
            "return { package = { name = \"pears\", version = \"1.2.0-rc.1\" } }\n",
        ),
    ];

    fn release() -> Release {
        "example/pears@v1.2.0-rc.1".parse().unwrap()
    }

    #[test]
    fn the_tag_must_have_the_files_that_were_checked() {
        let folder = TempDir::new().unwrap();
        for (path, text) in FILES {
            fs::write(folder.path().join(path), text).unwrap();
        }
        let host = Host {
            reserved: ReservedAliases::parse(NEOC_ALIASES).unwrap(),
            offered: &needs::all(),
        };
        let checked = Checked::read(folder.path(), &host).unwrap();
        let server = local::GitHub::start();
        let web = Web::new();
        let github = GitHub::at(&web, &server.url);
        let check = || check_tag_on(&github, &release(), &checked);
        let tag = |files: [(&str, &str); 2]| {
            let files = files.map(|(path, text)| (path.to_owned(), text.to_owned()));
            server.release("example/pears", "v1.2.0-rc.1", &files);
        };

        let error = check().unwrap_err();
        assert!(error.contains("with a tag `v1.2.0-rc.1`"), "{error}");
        tag([("init.luau", "return 4\n"), FILES[1]]);
        let error = check().unwrap_err();
        let expected = "does not have the same files as the package: `init.luau`";
        assert!(error.contains(expected), "{error}");
        tag(FILES);
        assert_eq!(check(), Ok(()));
    }

    #[test]
    fn a_missing_gh_is_an_error() {
        let folder = TempDir::new().unwrap();
        let gh = Command::new(folder.path().join("gh"));
        let error = create_with(gh, &release(), &[]).unwrap_err();
        assert!(error.contains("does not start"), "{error}");
    }

    /// `sh` reads the script, because Linux starts no file that another test has just inherited open.
    #[cfg(unix)]
    #[test]
    fn gh_makes_the_release_on_github_itself() {
        let folder = TempDir::new().unwrap();
        let script = "printf '%s\\n' \"${GH_HOST-no host}\" \"$@\" > asked\n[ ! -e fails ]\n";
        fs::write(folder.path().join("gh"), script).unwrap();
        let create = || {
            let mut gh = Command::new("sh");
            gh.arg("gh").current_dir(folder.path());
            gh.env("GH_HOST", "elsewhere.example");
            let files = ["out/pears.tar.gz", "out/SHA256SUMS"].map(PathBuf::from);
            create_with(gh, &release(), &files)
        };

        fs::write(folder.path().join("fails"), "").unwrap();
        let error = create().unwrap_err();
        assert!(error.contains("`gh` made no release"), "{error}");
        fs::remove_file(folder.path().join("fails")).unwrap();

        assert_eq!(create(), Ok(()));
        let asked = fs::read_to_string(folder.path().join("asked")).unwrap();
        assert_eq!(
            asked.lines().collect::<Vec<_>>(),
            [
                "no host",
                "release",
                "create",
                "v1.2.0-rc.1",
                "out/pears.tar.gz",
                "out/SHA256SUMS",
                "--repo",
                "github.com/example/pears",
                "--verify-tag",
                "--title",
                "v1.2.0-rc.1",
                "--notes",
                "Install with `neoc install example/pears@v1.2.0-rc.1`",
                "--prerelease",
            ]
        );
    }
}
