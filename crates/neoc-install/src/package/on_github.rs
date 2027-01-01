//! Makes a release on GitHub with the program `gh`, which has the user's account. neoc never sees or keeps that.

use std::{
    path::PathBuf,
    process::{Command, Stdio},
};

use super::check::Checked;
use crate::{
    Error,
    archive::Files,
    github::GitHub,
    release::Release,
    shown::{end_of_path, list_of},
    web::Web,
};

/// An installation takes the files of the package from the tag, and not from the release. So they must be those that were checked.
pub fn check_tag(release: &Release, checked: &Checked) -> Result<(), Error> {
    let web = Web::new();
    let archive = GitHub::new(&web)?.archive(release)?;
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
    let tag = release.tag();
    let mut gh = Command::new("gh");
    gh.args(["release", "create", &tag])
        .args(files)
        .args(["--repo", &release.repository.to_string()])
        .args(["--verify-tag", "--title", &tag])
        .args(["--notes", &format!("Install with `neoc install {release}`")]);
    if !release.version.pre.is_empty() {
        gh.arg("--prerelease");
    }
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
