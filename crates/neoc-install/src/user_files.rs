//! The files that an installation is prepared from, all in version control: the manifest, `neoc.lock`, and the one with the aliases.

use crate::{
    Error,
    aliases::ConfigurationFile,
    lock::{self, Lock},
    manifest::{self, Manifest},
    project::Project,
};

/// What everything is prepared from. It is read again and compared before the project changes, because these files are
/// read one after the other, and somebody can change them in the meantime.
#[derive(PartialEq)]
pub struct UserFiles {
    manifest: Option<String>,
    lock: Option<String>,
    pub settings: Settings,
}

/// The file with the aliases of the project, or the one to get them.
#[derive(PartialEq)]
pub struct Settings {
    pub file: ConfigurationFile,
    pub text: Option<String>,
}

impl Settings {
    pub fn read(project: &Project) -> Result<Self, Error> {
        let text = project.read(ConfigurationFile::Json.name())?;
        let luau_text = project.read(ConfigurationFile::Luau.name())?;
        let (file, text) = match (text, luau_text) {
            (Some(_), Some(_)) => {
                return Err(format!(
                    "{}: there is a {} too, and Luau does not take both",
                    project.path(ConfigurationFile::Luau.name()).display(),
                    ConfigurationFile::Json.name()
                ));
            }
            (None, Some(text)) => (ConfigurationFile::Luau, Some(text)),
            (text, None) => (ConfigurationFile::Json, text),
        };
        Ok(Self { file, text })
    }
}

impl UserFiles {
    pub fn read(project: &Project) -> Result<Self, Error> {
        Ok(Self {
            manifest: project.read(manifest::FILE)?,
            lock: project.read(lock::FILE)?,
            settings: Settings::read(project)?,
        })
    }

    /// By their places in the project. Both files that can have the aliases are there, because Luau takes only one of them.
    pub fn contents(&self) -> [(&'static str, Option<&str>); 4] {
        let settings = |file: ConfigurationFile| {
            let text = self.settings.text.as_deref();
            (file.name(), text.filter(|_| file == self.settings.file))
        };
        [
            (manifest::FILE, self.manifest.as_deref()),
            (lock::FILE, self.lock.as_deref()),
            settings(ConfigurationFile::Json),
            settings(ConfigurationFile::Luau),
        ]
    }

    pub fn manifest(&self, project: &Project) -> Result<Manifest, Error> {
        let text = self.manifest.as_deref();
        text.map_or_else(
            || Ok(Manifest::new(project.name())),
            |text| Manifest::parse(text, &project.path(manifest::FILE)),
        )
    }

    pub fn lock(&self, project: &Project) -> Result<Lock, Error> {
        let text = self.lock.as_deref();
        text.map_or_else(
            || Ok(Lock::default()),
            |text| Lock::parse(text, &project.path(lock::FILE)),
        )
    }
}
