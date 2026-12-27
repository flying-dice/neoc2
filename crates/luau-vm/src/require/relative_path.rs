//! How errors show a module that a script gets by relative paths, starting with a script that has one itself. As in Lute, these stay as they are,
//! and do not become whole paths. This is `normalizePath` of Luau's own programs, which Lute uses for it.

use std::path::{self, Path};

/// Such as `./pears` or `../shop/pears`. It has nothing in it that could be left out, but for the `./`.
#[derive(Clone)]
pub(super) struct RelativePath(Vec<u8>);

impl RelativePath {
    /// `None` for a name that is no relative path: a whole one, and one that starts in the home folder or in the library of the host.
    pub(super) fn of_name(name: &Path) -> Option<Self> {
        let is_relative =
            !name.has_root() && !name.starts_with("~") && !bytes_of(name).starts_with(b"@");
        // On Windows, `C:pears` has no root either.
        let is_relative =
            is_relative && !matches!(name.components().next(), Some(path::Component::Prefix(_)));
        is_relative.then(|| Self::from_parts(parts(bytes_of(name))))
    }

    pub(super) fn join(&self, path: &Path) -> Self {
        Self::from_parts(parts(&self.0).chain(parts(bytes_of(path))))
    }

    pub(super) fn parent(&self) -> Self {
        self.join(Path::new(".."))
    }

    /// The folder with the file that this is.
    pub(super) fn folder_of_file(&self) -> Self {
        let end = self.0.iter().rposition(|&byte| byte == b'/');
        Self(self.0[..end.unwrap_or(0)].to_owned())
    }

    pub(super) fn without_suffix(&self, length: usize) -> Self {
        Self(self.0[..self.0.len().saturating_sub(length)].to_owned())
    }

    pub(super) fn with_suffix(&self, suffix: &[u8]) -> Vec<u8> {
        [&self.0, suffix].concat()
    }

    fn from_parts<'a>(parts: impl Iterator<Item = &'a [u8]>) -> Self {
        let mut kept: Vec<&[u8]> = Vec::new();
        for part in parts {
            match part {
                b"" | b"." => {}
                b".." if kept.last().is_some_and(|&last| last != b"..") => _ = kept.pop(),
                part => kept.push(part),
            }
        }
        let start: &[u8] = if kept.first() == Some(&&b".."[..]) {
            b""
        } else {
            b"./"
        };
        Self([start, &kept.join(&b'/')].concat())
    }
}

fn parts(path: &[u8]) -> impl Iterator<Item = &[u8]> {
    path.split(|&byte| path::is_separator(byte.into()))
}

fn bytes_of(path: &Path) -> &[u8] {
    path.as_os_str().as_encoded_bytes()
}
