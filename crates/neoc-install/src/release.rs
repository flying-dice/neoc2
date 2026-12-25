use std::{fmt, str::FromStr};

use semver::Version;

use crate::{Error, names};

/// A repository on GitHub, in lower case, because GitHub does not tell upper from lower.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Repository {
    owner: String,
    name: String,
}

impl Repository {
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl FromStr for Repository {
    type Err = Error;

    /// Also as `git clone` takes it, with `.git` at the end. GitHub has no names that end so.
    fn from_str(text: &str) -> Result<Self, Error> {
        let path = text.to_ascii_lowercase();
        let parts = path.strip_suffix(".git").unwrap_or(&path).split_once('/');
        let parts = parts.filter(|(owner, name)| {
            names::is_valid(owner) && names::is_valid(name) && !name.ends_with(".git")
        });
        let Some((owner, name)) = parts else {
            return Err(format!(
                "`{text}` is not a repository on GitHub, such as `example/pears`"
            ));
        };
        // neoc has files of its own next to the folder.
        if name.starts_with('.') {
            return Err(format!(
                "`{text}` cannot be a package, because its name starts with a dot"
            ));
        }
        if !names::is_portable(owner) || !names::is_portable(name) {
            return Err(format!(
                "`{text}` cannot be a package, because not every system can have a folder with its name"
            ));
        }
        Ok(Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }
}

impl fmt::Display for Repository {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}/{}", self.owner, self.name)
    }
}

/// One version of a package, such as `example/pears@v1.2.0`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Release {
    pub repository: Repository,
    pub version: Version,
}

impl Release {
    pub fn tag(&self) -> String {
        format!("v{}", self.version)
    }

    pub fn release_line(&self) -> ReleaseLine {
        let Version {
            major,
            minor,
            patch,
            ..
        } = self.version;
        let compatible = match (major, minor) {
            (0, 0) => (0, 0, patch),
            (0, _) => (0, minor, 0),
            _ => (major, 0, 0),
        };
        ReleaseLine {
            repository: self.repository.clone(),
            compatible,
        }
    }
}

/// The versions of a package that can stand in for each other, by the rule that Cargo and npm have too: those that are the
/// same up to and with the first number that is not 0. So `1.2.0` and `1.9.3` can, but not `0.2.0` and `0.3.0`, nor `0.2.0`
/// and `2.0.0`. Unlike there, a pre-release stands in like any other version, because neoc takes one only if somebody names
/// it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReleaseLine {
    repository: Repository,
    compatible: (u64, u64, u64),
}

impl FromStr for Release {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        let Some((repository, version)) = text.split_once('@') else {
            return Err(format!("`{text}` has no version, such as `{text}@v1.2.0`"));
        };
        Ok(Self {
            repository: repository.parse()?,
            version: parse_version(version)?,
        })
    }
}

impl fmt::Display for Release {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}@{}", self.repository, self.tag())
    }
}

/// Reads a version as in a tag. The `v` can be left out.
pub fn parse_version(text: &str) -> Result<Version, Error> {
    let version = Version::parse(text.strip_prefix('v').unwrap_or(text))
        .map_err(|error| format!("`{text}` is not a version such as `v1.2.0`: {error}"))?;
    if !version.build.is_empty() {
        return Err(format!(
            "`{text}` cannot be used: neoc takes no version with a `+`, because that does not say which one is newer"
        ));
    }
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_is_written_as_github_names_it() {
        let release: Release = "Example/Pears@1.2.0".parse().unwrap();
        assert_eq!(release.to_string(), "example/pears@v1.2.0");
        let copied: Repository = "example/pears.git".parse().unwrap();
        assert_eq!(copied, release.repository);
        let copied: Repository = "Example/Pears.GIT".parse().unwrap();
        assert_eq!(copied, release.repository);
    }

    #[test]
    fn a_name_cannot_lead_to_another_folder() {
        for name in [
            "pears",
            "../pears",
            "example/..",
            "example/pears/x",
            "example/",
            "a\\b/c",
            "https://x/y",
            "example/aux",
            "con/pears",
            "example/.luaurc",
            "example/pears.git.GIT",
        ] {
            assert!(name.parse::<Repository>().is_err(), "{name}");
        }
    }

    #[test]
    fn versions_are_compatible_up_to_the_first_number_that_is_not_0() {
        let line = |version: &str| {
            format!("example/pears@{version}")
                .parse::<Release>()
                .unwrap()
                .release_line()
        };
        assert_eq!(line("1.2.0"), line("1.9.3"));
        assert_ne!(line("1.2.0"), line("2.0.0"));
        assert_eq!(line("0.2.1"), line("0.2.9"));
        assert_ne!(line("0.2.1"), line("0.3.0"));
        assert_ne!(line("0.0.1"), line("0.0.2"));
    }
}
