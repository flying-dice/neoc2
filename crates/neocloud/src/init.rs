//! `neocloud init`: writes a first app into a folder.

use std::path::Path;

use neoc_packages::new_files;

use crate::{
    app::{MAIN, Name},
    manifest,
};

const SCRIPT: &str = r#"local http = require("@neocloud/http")

http.on_request(function()
	return "Hello from NeoCloud"
end)
"#;

/// Returns the name of the app, which is made from that of the folder.
pub fn create(folder: &Path) -> Result<Name, String> {
    // Only the real path has a name for folders such as `.`.
    let real_folder = new_files::make_folder(folder)?;
    let folder_name = real_folder.file_name().unwrap_or_default();
    let name = Name::like(&folder_name.to_string_lossy());
    // No letter of a name has to be escaped.
    let manifest = format!("{{\n  \"app\": \"{name}\",\n  \"apis\": [\"@neocloud/http\"]\n}}\n");
    new_files::write(folder, &[(MAIN, SCRIPT), (manifest::FILE, &manifest)])?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::app::App;

    #[test]
    fn the_new_app_has_the_name_that_its_manifest_says() {
        let parent = tempfile::tempdir().unwrap();
        for (folder, name) in [("shop", "shop"), ("My Shop", "my-shop"), ("a/b_c", "b-c")] {
            let folder = parent.path().join(folder);
            assert_eq!(create(&folder).unwrap().to_string(), name);
            let app = App::from_folder(&folder).unwrap();
            assert_eq!(app.name.to_string(), name);
            assert!(app.manifest.unwrap().grants("@neocloud/http"));
        }
    }

    #[test]
    fn neither_file_is_written_if_one_is_there() {
        for (mine, other) in [(MAIN, manifest::FILE), (manifest::FILE, MAIN)] {
            let folder = tempfile::tempdir().unwrap();
            fs::write(folder.path().join(mine), "mine").unwrap();
            assert!(create(folder.path()).is_err());
            let content = fs::read_to_string(folder.path().join(mine));
            assert_eq!(content.unwrap(), "mine");
            assert!(!folder.path().join(other).exists());
        }
    }
}
