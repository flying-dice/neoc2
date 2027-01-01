//! What operators do with the releases that an app comes from.
//!
//! Each body and query is checked here, and no refusal repeats what was sent.

use std::{collections::BTreeSet, sync::Arc};

use axum::{
    Extension, Json,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode},
};
use serde_json::{Map, Value};
use tokio::sync::Semaphore;
use url::form_urlencoded;

use super::{
    LONGEST_UPLOAD, NO_ROOM, Refusal,
    guarded::{NotDone, done_to_its_end},
    seen_in, to_its_end, wants_revisions, with_revision,
};
use crate::{
    app::Name,
    body::Body,
    deployments::{Deployments, NotReleased, Promotion, SourceChange, Store},
    github::{self, Source},
    http::read_body,
    invoke::{LARGEST_REQUEST, TestRequest},
    policy::Capability,
};

const SOURCE_BODY: &str = r#"the body has to be such as `{"repository":"owner/repo","asset":"shop.tar.gz"}`, and can also have `automatic`, `pinned` and `resume`"#;
const PROMOTION_BODY: &str = r#"the body has to be such as `{"repository":"owner/repo","asset":"shop.tar.gz","tag":"v1","sha256":"...","grant":[]}`, with the `sha256` of the candidate in 64 lowercase digits"#;
const PUSH_QUERY: &str =
    "the query has to be empty, or have `repository`, `asset` and `tag` once each and nothing else";

impl From<NotReleased> for Refusal {
    fn from(problem: NotReleased) -> Self {
        match problem {
            NotReleased::NoSource => {
                let problem = "the app has no source of releases".to_owned();
                Self(StatusCode::NOT_FOUND, problem)
            }
            NotReleased::Refused(problem) => Self(StatusCode::CONFLICT, problem.to_string()),
            NotReleased::NotDeployed(problem) => problem.into(),
        }
    }
}

fn bad(problem: impl Into<String>) -> Refusal {
    Refusal(StatusCode::BAD_REQUEST, problem.into())
}

/// Unlike [`super::name_of`], it does not repeat a wrong name.
fn name_of(app: &str) -> Result<Name, Refusal> {
    Name::new(app).map_err(|_| bad("the path has no valid name of an app"))
}

async fn read(request: Request, room: Arc<Semaphore>) -> Result<Body, Refusal> {
    Ok(read_body(request.into_body(), LONGEST_UPLOAD, room, NO_ROOM).await?)
}

/// `None` unless it is an object that has only `known` names.
fn object(body: &[u8], known: &[&str]) -> Option<Map<String, Value>> {
    let object: Map<String, Value> = serde_json::from_slice(body).ok()?;
    let is_known = object.keys().all(|name| known.contains(&name.as_str()));
    is_known.then_some(object)
}

/// What is left out is as in a new source: manual, not pinned, and a pause after a rollback stays.
fn source_change(body: &[u8]) -> Result<SourceChange, Refusal> {
    let wrong = || bad(SOURCE_BODY);
    let known = ["repository", "asset", "automatic", "pinned", "resume"];
    let object = object(body, &known).ok_or_else(wrong)?;
    let text = |name: &str| object.get(name).and_then(Value::as_str).ok_or_else(wrong);
    let flag = |name: &str| {
        let flag = object.get(name).map_or(Some(false), Value::as_bool);
        flag.ok_or_else(wrong)
    };
    let pinned = match object.get("pinned") {
        None | Some(Value::Null) => None,
        Some(Value::String(tag)) => Some(checked_tag(tag)?),
        Some(_) => return Err(wrong()),
    };
    Ok(SourceChange {
        source: Source::new(text("repository")?, text("asset")?).map_err(bad)?,
        automatic: flag("automatic")?,
        pinned,
        resume: flag("resume")?,
    })
}

fn promotion(body: &[u8]) -> Result<Promotion, Refusal> {
    let wrong = || bad(PROMOTION_BODY);
    let known = ["repository", "asset", "tag", "sha256", "grant"];
    let object = object(body, &known).ok_or_else(wrong)?;
    let text = |name: &str| object.get(name).and_then(Value::as_str).ok_or_else(wrong);
    let sha256 = text("sha256")?;
    let is_digit = |byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    if sha256.len() != 64 || !sha256.bytes().all(is_digit) {
        return Err(wrong());
    }
    let grant = object.get("grant").and_then(Value::as_array);
    let grant = grant.ok_or_else(wrong)?.iter();
    let grant = grant.map(|name| name.as_str().and_then(Capability::parse));
    let grant = grant.collect::<Option<BTreeSet<_>>>();
    Ok(Promotion {
        source: Source::new(text("repository")?, text("asset")?).map_err(bad)?,
        tag: checked_tag(text("tag")?)?,
        sha256: sha256.to_owned(),
        grant: grant.ok_or_else(|| bad("`grant` has something that is no capability"))?,
    })
}

fn checked_tag(tag: &str) -> Result<String, Refusal> {
    if !github::is_tag(tag) {
        return Err(bad(github::UNUSABLE_TAG));
    }
    Ok(tag.to_owned())
}

/// The source and the tag of an archive that is sent, or `None` if the release is to be fetched. A `+` has to come as `%2B`.
fn pushed(query: &str) -> Result<Option<(Source, String)>, Refusal> {
    const NAMES: [&str; 3] = ["repository", "asset", "tag"];
    let wrong = || bad(PUSH_QUERY);
    let mut values = [None, None, None];
    for (name, value) in form_urlencoded::parse(query.as_bytes()) {
        let place = NAMES.iter().position(|known| *known == name);
        let place = place.filter(|&place| values[place].is_none());
        values[place.ok_or_else(wrong)?] = Some(value);
    }
    match values {
        [None, None, None] => Ok(None),
        [Some(repository), Some(asset), Some(tag)] => {
            let source = Source::new(&repository, &asset).map_err(bad)?;
            Ok(Some((source, checked_tag(&tag)?)))
        }
        _ => Err(wrong()),
    }
}

pub(super) async fn get_source<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, Refusal> {
    let name = name_of(&app)?;
    if wants_revisions(&headers) {
        let (summary, revision) = deployments.source_with_revision(&name).await?;
        return Ok(with_revision(summary, revision));
    }
    Ok(Json(deployments.source(&name).await?))
}

/// Like [`set_source`], but only for the app as the client has seen it. So it gives no source to an app that is not there.
pub(super) async fn set_source_seen<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Json<Value>, NotDone> {
    let name = name_of(&app)?;
    let seen = seen_in(request.headers())?;
    let change = source_change(read(request, room).await?.as_ref())?;
    done_to_its_end(async move {
        let (summary, revision) = deployments.set_source_seen(&name, seen, change).await?;
        Ok(with_revision(summary, revision))
    })
    .await
}

/// Like [`sync`], but only for the app as the client has seen it, and only for a release that the server fetches. It takes no archive.
pub(super) async fn sync_seen<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Json<Value>, NotDone> {
    let name = name_of(&app)?;
    let seen = seen_in(request.headers())?;
    let has_query = request.uri().query().is_some_and(|query| !query.is_empty());
    if has_query || !read(request, room).await?.content.is_empty() {
        let problem = "this takes neither a query nor a body: the server fetches the release";
        return Err(bad(problem).into());
    }
    done_to_its_end(async move {
        let (summary, revision) = deployments.sync_seen(&name, seen).await?;
        Ok(with_revision(summary, revision))
    })
    .await
}

/// Like [`promote`], but only for the app as the client has seen it.
pub(super) async fn promote_seen<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Json<Value>, NotDone> {
    let name = name_of(&app)?;
    let seen = seen_in(request.headers())?;
    let promotion = promotion(read(request, room).await?.as_ref())?;
    done_to_its_end(async move {
        let (summary, revision) = deployments.promote_seen(&name, seen, promotion).await?;
        Ok(with_revision(summary, revision))
    })
    .await
}

pub(super) async fn set_source<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Json<Value>, Refusal> {
    let name = name_of(&app)?;
    let change = source_change(read(request, room).await?.as_ref())?;
    let summary = to_its_end(async move { Ok(deployments.set_source(&name, change).await?) });
    Ok(Json(summary.await?))
}

pub(super) async fn sync<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Json<Value>, Refusal> {
    let name = name_of(&app)?;
    // Before the archive is read, which can take long.
    let pushed = pushed(request.uri().query().unwrap_or_default())?;
    let archive = read(request, room).await?;
    let summary = match pushed {
        Some(_) if archive.content.is_empty() => {
            return Err(bad("the body has to be the archive of the release"));
        }
        None if !archive.content.is_empty() => {
            return Err(bad(
                "an archive needs `repository`, `asset` and `tag` in the query",
            ));
        }
        // The archive keeps its room while it waits for other changes.
        Some((source, tag)) => {
            to_its_end(async move { Ok(deployments.push(&name, source, tag, archive).await?) })
                .await?
        }
        None => to_its_end(async move { Ok(deployments.sync(&name).await?) }).await?,
    };
    Ok(Json(summary))
}

pub(super) async fn preview<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Json<Value>, Refusal> {
    let name = name_of(&app)?;
    let body = read(request, room).await?;
    if body.content.len() > LARGEST_REQUEST {
        let size = LARGEST_REQUEST >> 20;
        let problem = format!("a request for a preview has more than {size} MiB");
        return Err(Refusal(StatusCode::PAYLOAD_TOO_LARGE, problem));
    }
    // The problem is left out because it could have a part of the body in it.
    let test = TestRequest::parse(&name, body.as_ref())
        .map_err(|_| bad("the body is no valid request for a preview"))?;
    if test.version.is_some() {
        return Err(bad(
            "a preview is of the candidate, so that it takes no `version`",
        ));
    }
    let answer = to_its_end(async move {
        let answer = deployments.preview(&name, test).await;
        // Until now, `test` can have been as large.
        drop(body);
        Ok(answer?)
    });
    Ok(Json(answer.await?))
}

pub(super) async fn promote<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Json<Value>, Refusal> {
    let name = name_of(&app)?;
    let promotion = promotion(read(request, room).await?.as_ref())?;
    let summary = to_its_end(async move { Ok(deployments.promote(&name, promotion).await?) });
    Ok(Json(summary.await?))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const SECRET: &str = "<secret>";

    fn assert_refused<T>(result: Result<T, Refusal>, input: &str) {
        let Err(Refusal(status, problem)) = result else {
            panic!("{input} is accepted");
        };
        assert_eq!(status, StatusCode::BAD_REQUEST, "{input}");
        assert!(!problem.contains(SECRET), "{problem}");
    }

    #[test]
    fn a_source_needs_only_its_repository_and_asset() {
        let body = br#"{"repository":"a/shop","asset":"shop.tar.gz"}"#;
        let change = source_change(body).ok().expect("it is refused");
        assert_eq!(change.source, Source::new("a/shop", "shop.tar.gz").unwrap());
        assert_eq!(change.pinned, None);
        assert!(!change.automatic && !change.resume);

        let body = json!({
            "repository": "a/shop", "asset": "shop.tar.gz",
            "automatic": true, "pinned": "v1", "resume": true,
        });
        let change = source_change(body.to_string().as_bytes());
        let change = change.ok().expect("it is refused");
        assert_eq!(change.pinned.as_deref(), Some("v1"));
        assert!(change.automatic && change.resume);
    }

    #[test]
    fn wrong_sources_are_refused() {
        for body in ["", "[]", SECRET, r#"{"repository":"a/shop"}"#] {
            assert_refused(source_change(body.as_bytes()), body);
        }
        for (name, value) in [
            ("repository", json!(SECRET)),
            ("asset", json!(SECRET)),
            ("automatic", json!(SECRET)),
            ("automatic", Value::Null),
            ("resume", json!(1)),
            ("pinned", json!(SECRET)),
            ("pinned", json!(false)),
            (SECRET, json!(true)),
        ] {
            let mut body = json!({ "repository": "a/shop", "asset": "shop.tar.gz" });
            body[name] = value;
            let body = body.to_string();
            assert_refused(source_change(body.as_bytes()), &body);
        }
    }

    #[test]
    fn a_promotion_names_its_source_one_content_and_its_grants() {
        let good = json!({
            "repository": "a/shop", "asset": "shop.tar.gz",
            "tag": "v1", "sha256": "0a".repeat(32), "grant": [],
        });
        let read = promotion(good.to_string().as_bytes());
        let read = read.ok().expect("it is refused");
        assert_eq!(read.source, Source::new("a/shop", "shop.tar.gz").unwrap());
        assert_eq!((read.tag.as_str(), read.sha256.len()), ("v1", 64));
        assert!(read.grant.is_empty());
        for name in ["repository", "asset", "tag", "sha256", "grant"] {
            let mut body = good.clone();
            body.as_object_mut().unwrap().remove(name);
            let body = body.to_string();
            assert_refused(promotion(body.as_bytes()), &body);
        }
        for (name, value) in [
            ("repository", json!(SECRET)),
            ("repository", Value::Null),
            ("asset", json!(SECRET)),
            ("asset", json!(1)),
            ("tag", json!(SECRET)),
            ("tag", Value::Null),
            ("sha256", json!(SECRET)),
            ("sha256", json!("0A".repeat(32))),
            ("grant", Value::Null),
            ("grant", json!([SECRET])),
            ("grant", json!([1])),
            (SECRET, json!(true)),
        ] {
            let mut body = good.clone();
            body[name] = value;
            let body = body.to_string();
            assert_refused(promotion(body.as_bytes()), &body);
        }
    }

    #[test]
    fn a_push_names_its_whole_release() {
        assert!(matches!(pushed(""), Ok(None)));
        let query = "repository=a%2Fshop&asset=shop.tar.gz&tag=v1%2B2";
        let (source, tag) = pushed(query).ok().flatten().expect("it is refused");
        assert_eq!(source, Source::new("a/shop", "shop.tar.gz").unwrap());
        assert_eq!(tag, "v1+2");
        for query in [
            "tag=v1",
            "repository=a/shop&asset=shop.tar.gz",
            "repository=a/shop&asset=shop.tar.gz&tag=v1&tag=v1",
            "repository=a/shop&asset=shop.tar.gz&tag=v1&<secret>=1",
            "repository=a/shop&asset=shop.tar.gz&tag=<secret>",
            "repository=<secret>&asset=shop.tar.gz&tag=v1",
            "repository=a/shop&asset=<secret>&tag=v1",
        ] {
            assert_refused(pushed(query), query);
        }
    }

    #[test]
    fn a_wrong_name_is_not_repeated() {
        assert_refused(name_of(SECRET), SECRET);
    }
}
