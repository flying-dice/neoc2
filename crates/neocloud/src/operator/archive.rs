//! The `.tar.gz` that an operator sends. Each is checked here as the server does it, so that nothing is sent that cannot be an app.

use std::{
    fs::{self, File},
    io::{self, Read},
    path::Path,
};

use flate2::{Compression, write::GzEncoder};
use tar::{Builder, Header};

use crate::{
    app::{App, AppFiles, Name},
    http::LARGEST_BODY,
};

/// `path` is a folder or a `.tar.gz`. Of a folder, only what counts as part of an app is sent, which no hidden file but `.luaurc` does.
pub fn to_deploy(name: &Name, path: &Path) -> Result<Vec<u8>, String> {
    let found = fs::symlink_metadata(path);
    let found = found.map_err(|error| format!("{}: {error}", path.display()))?;
    if !found.is_dir() {
        return read(name, path);
    }
    let app = App::from_named_folder(name.clone(), path)?;
    let archive = pack(&app.files).map_err(|_| "the files of the app cannot be packed")?;
    check_size(&archive)?;
    Ok(archive)
}

/// As it is, because a release is known by its bytes.
pub fn read(name: &Name, file: &Path) -> Result<Vec<u8>, String> {
    let fail = |error: io::Error| format!("{}: {error}", file.display());
    // Before it is opened, which waits for the other end of a pipe.
    if !fs::symlink_metadata(file).map_err(fail)?.is_file() {
        return Err(format!("{}: a link or no ordinary file", file.display()));
    }
    let mut archive = Vec::new();
    // One more byte shows that it is too large.
    let mut start = File::open(file)
        .map_err(fail)?
        .take(LARGEST_BODY as u64 + 1);
    start.read_to_end(&mut archive).map_err(fail)?;
    check_size(&archive)?;
    App::from_archive(name.clone(), &archive)?;
    Ok(archive)
}

fn check_size(archive: &[u8]) -> Result<(), String> {
    if archive.len() > LARGEST_BODY {
        let size = LARGEST_BODY >> 20;
        return Err(format!("the archive has more than {size} MiB"));
    }
    Ok(())
}

/// The same files always give the same bytes.
fn pack(files: &AppFiles) -> io::Result<Vec<u8>> {
    let mut archive = Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    for (path, content) in files.iter() {
        let mut header = Header::new_gnu();
        header.set_mode(0o644);
        header.set_mtime(0);
        header.set_size(content.len() as u64);
        archive.append_data(&mut header, path, content)?;
    }
    archive.into_inner()?.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shop() -> Name {
        Name::new("shop").unwrap()
    }

    #[test]
    fn a_folder_is_sent_without_what_is_no_part_of_the_app() {
        let folder = tempfile::tempdir().unwrap();
        for (path, content) in [
            ("main.luau", "1"),
            ("neocloud.json", r#"{ "app": "shop" }"#),
            (".env", "pears"),
            ("notes.txt", "pears"),
            (".git/a.luau", "pears"),
            ("public/index.html", "<p>"),
            ("public/.env", "pears"),
        ] {
            let path = folder.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        let archive = to_deploy(&shop(), folder.path()).unwrap();
        assert_eq!(to_deploy(&shop(), folder.path()).unwrap(), archive);
        // All entries, not only those that the server would take.
        let unpacked = flate2::read::GzDecoder::new(&archive[..]);
        let mut unpacked = tar::Archive::new(unpacked);
        let paths = unpacked.entries().unwrap().map(|entry| {
            let entry = entry.unwrap();
            String::from_utf8(entry.path_bytes().into_owned()).unwrap()
        });
        let expected = ["main.luau", "neocloud.json", "public/index.html"];
        assert_eq!(paths.collect::<Vec<_>>(), expected);

        let other = Name::new("blog").unwrap();
        assert!(to_deploy(&other, folder.path()).is_err());
    }

    #[test]
    fn an_archive_is_sent_as_it_is_if_it_is_an_app() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("main.luau"), "1").unwrap();
        let archive = to_deploy(&shop(), folder.path()).unwrap();
        let file = folder.path().join("shop.tgz");
        fs::write(&file, &archive).unwrap();
        assert!(to_deploy(&shop(), &file).is_ok_and(|read| read == archive));

        // A release is no folder.
        assert!(read(&shop(), folder.path()).is_err());
        fs::write(&file, &archive[..archive.len() - 4]).unwrap();
        assert!(read(&shop(), &file).is_err());
        fs::write(&file, vec![0; LARGEST_BODY + 1]).unwrap();
        let problem = read(&shop(), &file).unwrap_err();
        assert!(problem.contains("8 MiB"), "{problem}");
        assert!(read(&shop(), &folder.path().join("none")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_refused() {
        use std::os::unix::fs::symlink;

        let folder = tempfile::tempdir().unwrap();
        let app = folder.path().join("app");
        fs::create_dir(&app).unwrap();
        fs::write(app.join("main.luau"), "1").unwrap();
        let file = folder.path().join("shop.tgz");
        fs::write(&file, to_deploy(&shop(), &app).unwrap()).unwrap();
        for (target, link) in [(&app, "to-app"), (&file, "to-file")] {
            let link = folder.path().join(link);
            symlink(target, &link).unwrap();
            assert!(to_deploy(&shop(), &link).is_err());
        }
        symlink(&file, app.join("other.luau")).unwrap();
        assert!(to_deploy(&shop(), &app).is_err());
    }
}
