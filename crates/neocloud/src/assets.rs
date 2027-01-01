//! The files that everyone can read: those in `public/` of an app with a manifest. The server answers with them itself, and gives all other requests to the app.

use std::sync::Arc;

use axum::{
    body::Bytes,
    http::{
        HeaderValue, Method,
        header::{CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS},
    },
    response::Response,
};

use crate::app::App;

/// In front of the path of each.
pub const FOLDER: &str = "public/";
/// Stands for its folder.
const INDEX: &str = "index.html";

/// One file, which is not copied for an answer.
struct Asset {
    app: Arc<App>,
    path: String,
}

impl AsRef<[u8]> for Asset {
    fn as_ref(&self) -> &[u8] {
        self.app.files.get(&self.path).unwrap_or_default()
    }
}

/// The answer if this request is for such a file. `path` is as it was sent, from the `/` behind the name of the app.
pub fn answer(app: &Arc<App>, method: &Method, path: &str) -> Option<Response> {
    if app.manifest.is_none() || !matches!(*method, Method::GET | Method::HEAD) {
        return None;
    }
    let path = file_at(path)?;
    app.files.get(&path)?;
    let kind = content_type(&path);
    let app = app.clone();
    let mut response = Response::new(Bytes::from_owner(Asset { app, path }).into());
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(kind));
    // A browser is not to guess another one.
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    Some(response)
}

/// The path in the app that a URL leads to, always one in [`FOLDER`]. `None` if a part of it is no plain name.
fn file_at(path: &str) -> Option<String> {
    let mut parts = path.strip_prefix('/')?.split('/').peekable();
    let mut names = Vec::new();
    while let Some(part) = parts.next() {
        let name = decode(part)?;
        if name.is_empty() && parts.peek().is_none() {
            names.push(INDEX.to_owned());
            break;
        }
        // Hidden files belong to nobody, and `..` is one of these too.
        if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', '\0']) {
            return None;
        }
        names.push(name);
    }
    Some(format!("{FOLDER}{}", names.join("/")))
}

/// Once, so that what is encoded twice names a file with a `%`.
fn decode(part: &str) -> Option<String> {
    let mut bytes = part.bytes();
    let mut decoded = Vec::new();
    while let Some(byte) = bytes.next() {
        decoded.push(if byte == b'%' {
            let mut digit = || char::from(bytes.next()?).to_digit(16);
            let (first, second) = (digit()?, digit()?);
            // Each digit is less than 16.
            (first * 16 + second) as u8
        } else {
            byte
        });
    }
    String::from_utf8(decoded).ok()
}

pub fn content_type(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or_default();
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    match extension.unwrap_or_default().to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "txt" | "luau" | "lua" => "text/plain; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "xml" => "application/xml",
        "wasm" => "application/wasm",
        "pdf" => "application/pdf",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, env, fs, path::Path};

    use crate::app::{AppFiles, Name};

    use super::*;

    #[test]
    fn a_url_leads_only_into_the_folder() {
        for (path, file) in [
            ("/", Some("public/index.html")),
            ("/docs/", Some("public/docs/index.html")),
            ("/docs", Some("public/docs")),
            ("/a%20b.js", Some("public/a b.js")),
            ("/%2541", Some("public/%41")),
            ("/main.luau", Some("public/main.luau")),
            ("/public/a.js", Some("public/public/a.js")),
            ("", None),
            ("//", None),
            ("/a//b", None),
            ("/../main.luau", None),
            ("/a/../../main.luau", None),
            ("/%2e%2e/main.luau", None),
            ("/%2E%2E%2Fmain.luau", None),
            ("/..%2fmain.luau", None),
            ("/a%2fb", None),
            ("/a%5cb", None),
            ("/a\\..\\b", None),
            ("/a%00", None),
            ("/.luaurc", None),
            ("/a/./b", None),
            ("/%", None),
            ("/%4", None),
            ("/%+1", None),
            ("/%zz", None),
            ("/%ff", None),
        ] {
            assert_eq!(file_at(path).as_deref(), file, "{path}");
        }
    }

    fn app(files: &[(&str, &[u8])]) -> Arc<App> {
        let files = files.iter();
        let files = files.map(|(path, content)| ((*path).to_owned(), content.to_vec()));
        let files = AppFiles::from(files.collect::<BTreeMap<_, _>>());
        Arc::new(App::new(Name::new("shop").unwrap(), files).unwrap())
    }

    #[test]
    fn only_apps_with_a_manifest_have_public_files() {
        let files: [(&str, &[u8]); 4] = [
            ("main.luau", b""),
            ("public/index.html", b"<p>"),
            ("public/logo.png", &[0x89, 0xff, 0]),
            ("neocloud.json", b"{}"),
        ];
        let get = |app: &Arc<App>, method, path| {
            let response = answer(app, &method, path)?;
            let kind = response.headers()[CONTENT_TYPE].to_str().unwrap();
            Some(kind.to_owned())
        };
        let shop = app(&files);
        let page = "text/html; charset=utf-8".to_owned();
        assert_eq!(get(&shop, Method::GET, "/"), Some(page.clone()));
        assert_eq!(get(&shop, Method::HEAD, "/index.html"), Some(page));
        let logo = get(&shop, Method::GET, "/logo.png");
        assert_eq!(logo.as_deref(), Some("image/png"));
        assert_eq!(get(&shop, Method::POST, "/"), None);
        for private in ["/main.luau", "/neocloud.json", "/../neocloud.json", "/no"] {
            assert_eq!(get(&shop, Method::GET, private), None, "{private}");
        }
        assert_eq!(get(&app(&files[..3]), Method::GET, "/"), None);
    }

    /// With real apps as they are deployed: each a folder `NAME`, and the same as `NAME.tar.gz` beside it.
    #[test]
    #[ignore = "needs NEOCLOUD_FIXTURES, a folder with built apps"]
    fn notes_vanilla_is_the_same_from_its_folder_and_its_archive() {
        let fixtures = env::var_os("NEOCLOUD_FIXTURES").expect("NEOCLOUD_FIXTURES is not set");
        let fixtures = Path::new(&fixtures);
        let folder = fixtures.join("notes-vanilla");
        let of_folder = App::from_folder(&folder).unwrap();
        let archive = fs::read(fixtures.join("notes-vanilla.tar.gz")).unwrap();
        let of_archive = App::from_archive(Name::new("notes-vanilla").unwrap(), &archive).unwrap();
        assert_eq!(of_folder.name, of_archive.name);
        // Not with `assert_eq`, which would print megabytes.
        assert!(of_folder.files.iter().eq(of_archive.files.iter()));

        let app = Arc::new(of_archive);
        assert!(answer(&app, &Method::GET, "/").is_some());
        let mut count = 0;
        for (path, content) in of_folder.files.iter() {
            assert!(content == fs::read(folder.join(path)).unwrap(), "{path}");
            if let Some(public) = path.strip_prefix(FOLDER) {
                let url = format!("/{public}");
                assert!(answer(&app, &Method::GET, &url).is_some(), "{url}");
                count += 1;
            }
        }
        assert!(count > 10, "{count}");
        assert!(answer(&app, &Method::GET, "/main.luau").is_none());
        assert!(answer(&app, &Method::GET, "/api/health").is_none());
    }
}
