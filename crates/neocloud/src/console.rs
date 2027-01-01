//! The page with which people use the API, at `/console/`. Everyone can load it, since it has no data: it asks for the token, and sends that to the API.
//!
//! Its files are in the program. `console/scripts/pack.mjs` makes their archive from what Vite builds.

use std::{
    collections::BTreeMap,
    io::{self, Read},
    sync::Arc,
};

use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::{
        HeaderMap, HeaderName, HeaderValue, StatusCode, Uri,
        header::{
            CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, LOCATION, REFERRER_POLICY,
            X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
        },
    },
    response::{IntoResponse, Response},
    routing::get,
};
use flate2::read::GzDecoder;
use tar::Archive;

use crate::assets::content_type;

const ROOT: &str = "/console/";
const INDEX: &str = "index.html";
/// The names of the files in here change with their content.
const HASHED: &str = "assets/";
/// `build.rs` says what to do if it is missing.
static ARCHIVE: &[u8] = include_bytes!("../console.tar.gz");

/// The page loads nothing from other servers, and no other page can show it in a frame. Its components write `style` attributes and elements.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
    img-src 'self' data:; font-src 'self' data:; connect-src 'self'; \
    base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// By their paths behind [`ROOT`]. Nothing else can be read, whatever a URL says.
type Files = BTreeMap<String, Bytes>;

/// Fails only if the archive is damaged.
pub fn router() -> io::Result<Router> {
    let files = Arc::new(unpack(ARCHIVE)?);
    let to_root = || async { (StatusCode::PERMANENT_REDIRECT, [(LOCATION, ROOT)]) };
    Ok(Router::new()
        .route("/console", get(to_root))
        .route("/console/", get(answer))
        .route("/console/{*path}", get(answer))
        .with_state(files))
}

fn unpack(archive: &[u8]) -> io::Result<Files> {
    let mut files = Files::new();
    for entry in Archive::new(GzDecoder::new(archive)).entries()? {
        let mut entry = entry?;
        let path = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let mut content = Vec::new();
        entry.read_to_end(&mut content)?;
        files.insert(path, content.into());
    }
    if !files.contains_key(INDEX) {
        let problem = "the console in this program has no page";
        return Err(io::Error::new(io::ErrorKind::InvalidData, problem));
    }
    Ok(files)
}

/// The path is compared as it was sent. Nothing decodes it, because no file has a name that a browser would encode.
async fn answer(State(files): State<Arc<Files>>, uri: Uri) -> Response {
    let path = uri.path().strip_prefix(ROOT).unwrap_or_default();
    let path = if is_page(path) { INDEX } else { path };
    let mut headers = HeaderMap::new();
    for (name, value) in [
        (CONTENT_SECURITY_POLICY, POLICY),
        (X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (X_FRAME_OPTIONS, "DENY"),
        (REFERRER_POLICY, "no-referrer"),
        // Apps have the same origin. Without this, one that opens the console in a window could read it. It only helps while the page of the app has another
        // policy, so `http.rs` drops this header from apps and refuses them service workers. That is no isolation: only another origin would be.
        (
            HeaderName::from_static("cross-origin-opener-policy"),
            "same-origin",
        ),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    let Some(content) = files.get(path) else {
        // Another version of the server can have it.
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        let problem = "the console has no such file";
        return (StatusCode::NOT_FOUND, headers, problem).into_response();
    };
    let caching = if path.starts_with(HASHED) {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    headers.insert(CACHE_CONTROL, HeaderValue::from_static(caching));
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type(path)));
    (headers, content.clone()).into_response()
}

/// Whether the page itself shows what is at this path, such as `p/shop/logs`. What looks like a file is none, so that a missing one is no page with status 200,
/// and neither is what somebody meant for the API or an app.
fn is_page(path: &str) -> bool {
    if path.is_empty() {
        return true;
    }
    let mut parts = path.strip_suffix('/').unwrap_or(path).split('/');
    let is_plain = |part: &str| {
        let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_~".contains(&byte);
        !part.is_empty() && part.bytes().all(is_plain)
    };
    let first = parts.next().unwrap_or_default();
    !["api", "apps", "assets"].contains(&first) && is_plain(first) && parts.all(is_plain)
}

#[cfg(test)]
mod tests {
    use axum::{
        body::{Body, to_bytes},
        http::{
            Method, Request,
            header::{ALLOW, CONTENT_LENGTH},
        },
    };
    use hyper::service::Service;
    use hyper_util::service::TowerToHyperService;

    use super::*;

    async fn send(method: Method, path: &str) -> (StatusCode, HeaderMap, Bytes) {
        let request = Request::builder().method(method).uri(path);
        let request = request.body(Body::empty()).unwrap();
        let service = TowerToHyperService::new(router().unwrap());
        let (head, body) = service.call(request).await.unwrap().into_parts();
        let body = to_bytes(body, usize::MAX).await.unwrap();
        (head.status, head.headers, body)
    }

    /// The URLs in the `src` and `href` of the page.
    fn links(page: &str) -> Vec<&str> {
        let behind = page.split("src=\"").skip(1);
        let behind = behind.chain(page.split("href=\"").skip(1));
        behind.map(|rest| rest.split('"').next().unwrap()).collect()
    }

    #[tokio::test]
    async fn the_page_and_all_that_it_names_are_in_the_program() {
        let (status, headers, page) = send(Method::GET, ROOT).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[CONTENT_TYPE], "text/html; charset=utf-8");
        assert_eq!(headers[CACHE_CONTROL], "no-cache");
        assert_eq!(headers[CONTENT_SECURITY_POLICY], POLICY);
        assert_eq!(headers[X_CONTENT_TYPE_OPTIONS], "nosniff");
        let page = str::from_utf8(&page).unwrap();
        // The policy would stop it.
        assert!(!page.contains("<script>"), "{page}");
        let links = links(page);
        for kind in [".js", ".css"] {
            assert!(links.iter().any(|link| link.ends_with(kind)), "{links:?}");
        }
        for link in links {
            // Also not one on another server.
            assert!(link.starts_with(ROOT), "{link}");
            let (status, _, content) = send(Method::GET, link).await;
            assert_eq!(status, StatusCode::OK, "{link}");
            assert!(!content.is_empty(), "{link}");
        }
    }

    #[tokio::test]
    async fn every_file_has_its_type_and_its_time_in_caches() {
        for (path, content) in unpack(ARCHIVE).unwrap() {
            assert!(!path.ends_with(".map"), "{path}");
            let (status, headers, body) = send(Method::GET, &format!("{ROOT}{path}")).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            assert!(body == content, "{path}");
            assert_ne!(headers[CONTENT_TYPE], "application/octet-stream", "{path}");
            assert_eq!(headers[X_CONTENT_TYPE_OPTIONS], "nosniff", "{path}");
            let is_kept = headers[CACHE_CONTROL]
                .to_str()
                .unwrap()
                .contains("immutable");
            assert_eq!(is_kept, path.starts_with(HASHED), "{path}");
        }
    }

    #[tokio::test]
    async fn the_path_without_its_slash_leads_to_the_page() {
        let (status, headers, _) = send(Method::GET, "/console").await;
        assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
        assert_eq!(headers[LOCATION], ROOT);
    }

    #[tokio::test]
    async fn paths_of_the_page_give_the_page() {
        let (_, _, page) = send(Method::GET, ROOT).await;
        for path in ["cluster", "p/shop", "p/shop/logs", "p/team~shop/logs/"] {
            let (status, headers, body) = send(Method::GET, &format!("{ROOT}{path}")).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            assert_eq!(headers[CACHE_CONTROL], "no-cache", "{path}");
            assert!(body == page, "{path}");
        }
    }

    #[tokio::test]
    async fn nothing_else_is_there() {
        for path in [
            "assets/no.js",
            "assets/",
            "assets",
            "no.png",
            "p/shop/no.js",
            "api/apps",
            "apps/shop/",
            "../Cargo.toml",
            "assets/../index.html",
            "%2e%2e/Cargo.toml",
            "..%2fCargo.toml",
            "index%2ehtml",
            "/index.html",
            "p//shop",
            "//",
            ".env",
            "a%00",
        ] {
            let (status, headers, body) = send(Method::GET, &format!("{ROOT}{path}")).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            assert_eq!(headers[CACHE_CONTROL], "no-store", "{path}");
            assert_eq!(body, "the console has no such file", "{path}");
        }
    }

    #[tokio::test]
    async fn a_head_is_that_of_the_file_and_nothing_can_be_sent() {
        for path in [ROOT, "/console/p/shop"] {
            let (_, of_get, page) = send(Method::GET, path).await;
            let (status, of_head, body) = send(Method::HEAD, path).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            assert!(body.is_empty(), "{path}");
            assert_eq!(of_head, of_get, "{path}");
            assert_eq!(of_head[CONTENT_LENGTH], page.len().to_string(), "{path}");
        }
        for method in [Method::POST, Method::PUT, Method::DELETE] {
            let (status, headers, _) = send(method, ROOT).await;
            assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
            assert_eq!(headers[ALLOW], "GET,HEAD");
        }
    }

    #[test]
    fn a_damaged_archive_is_an_error() {
        assert!(unpack(&ARCHIVE[..ARCHIVE.len() / 2]).is_err());
        assert!(unpack(b"").is_err());
    }
}
