//! What operators reach with the server's token.

use std::{
    io::{self, Write},
    sync::Arc,
    time::Duration,
};

use axum::{
    Extension, Json, Router,
    extract::{Path, Request, State},
    http::{
        Method, StatusCode, Uri,
        header::{AUTHORIZATION, WWW_AUTHENTICATE},
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{any, delete, get, post},
};
use serde_json::{Value, json};
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;

use crate::{
    app::{Name, Version},
    apps::{self, AnyError},
    deployments::{Deployments, NotDeployed, NotRolledBack, NotStored, Store},
    http::{path_of, read_body},
};

/// More than a request to an app has, because only operators send these.
const LONGEST_UPLOAD: Duration = Duration::from_secs(300);
/// In bytes, of all uploads that are not deployed yet. No app takes of it, so none holds up a deployment.
const ROOM_FOR_UPLOADS: usize = 64 << 20;
const NO_ROOM: &str = "the server has no room for the upload now";

pub fn router<S: Store>(deployments: Arc<Deployments<S>>, token: String) -> Router {
    let room_for_uploads = Arc::new(Semaphore::new(ROOM_FOR_UPLOADS));
    Router::new()
        .route("/api/apps", get(list))
        .route("/api/apps/{app}", delete(remove))
        .route("/api/apps/{app}/deployments", get(versions).post(deploy))
        .route("/api/apps/{app}/rollback", post(roll_back))
        // Otherwise the apps would answer for these.
        .route("/api/", any(no_such_path))
        .route("/api/{*rest}", any(no_such_path))
        // Before the layers, so that they are around it too.
        .method_not_allowed_fallback(no_such_method)
        .layer(Extension(room_for_uploads))
        .route_layer(middleware::from_fn_with_state(token.into(), check_token))
        .with_state(deployments)
}

struct Refusal(StatusCode, String);

impl From<(StatusCode, String)> for Refusal {
    fn from((status, problem): (StatusCode, String)) -> Self {
        Self(status, problem)
    }
}

/// The details are for whoever has the server.
fn database_failed(error: &AnyError, problem: &str) -> Refusal {
    // Goes on if nobody can read it.
    let _ = writeln!(io::stderr(), "database: {error}");
    Refusal(StatusCode::INTERNAL_SERVER_ERROR, problem.to_owned())
}

impl From<NotStored> for Refusal {
    fn from(problem: NotStored) -> Self {
        let (error, problem) = match problem {
            NotStored::Failed(error) => (
                error,
                "the database of the server fails: nothing has changed",
            ),
            NotStored::Unsure(error) => (
                error,
                "the database of the server did not confirm the change: send it again",
            ),
        };
        database_failed(&error, problem)
    }
}

impl From<NotDeployed> for Refusal {
    fn from(problem: NotDeployed) -> Self {
        match problem {
            NotDeployed::DoesNotRun(problem) => Self(StatusCode::UNPROCESSABLE_ENTITY, problem),
            NotDeployed::NotStored(problem) => problem.into(),
        }
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        let Self(status, problem) = self;
        (status, Json(json!({ "error": problem }))).into_response()
    }
}

/// Before anything else of a request is read.
async fn check_token(State(token): State<Arc<str>>, request: Request, next: Next) -> Response {
    let sent = request.headers().get(AUTHORIZATION);
    let sent = sent.and_then(|sent| sent.as_bytes().strip_prefix(b"Bearer "));
    // How long this takes tells nothing about the token but its length.
    let is_allowed = sent.is_some_and(|sent| sent.ct_eq(token.as_bytes()).into());
    if is_allowed {
        return next.run(request).await;
    }
    let problem = "this needs the token of the server".to_owned();
    let refusal = Refusal(StatusCode::UNAUTHORIZED, problem);
    ([(WWW_AUTHENTICATE, "Bearer")], refusal).into_response()
}

/// Its `code` tells a client that this server is too old or too new for it, not that something is missing.
fn unsupported(status: StatusCode, method: &Method, uri: &Uri) -> Response {
    let problem = format!("this server has no `{method} {}`", uri.path());
    let body = json!({ "code": "unsupported", "error": problem });
    (status, Json(body)).into_response()
}

async fn no_such_path(method: Method, uri: Uri) -> Response {
    unsupported(StatusCode::NOT_FOUND, &method, &uri)
}

async fn no_such_method(method: Method, uri: Uri) -> Response {
    unsupported(StatusCode::METHOD_NOT_ALLOWED, &method, &uri)
}

fn name_of(app: &str) -> Result<Name, Refusal> {
    Name::new(app).map_err(|problem| Refusal(StatusCode::BAD_REQUEST, problem))
}

fn no_app(name: &Name) -> Refusal {
    Refusal(StatusCode::NOT_FOUND, format!("there is no app `{name}`"))
}

fn view(name: &Name, state: &str, version: Version) -> Value {
    let path = path_of(name);
    json!({ "name": name.to_string(), "path": path, "state": state, "version": version.number() })
}

const RUNNING: &str = "running";

async fn list<S: Store>(State(deployments): State<Arc<Deployments<S>>>) -> Json<Value> {
    let apps = deployments.apps.list();
    let apps = apps.iter().map(|(name, live)| {
        let state = match live.state {
            apps::State::Starting => "starting",
            apps::State::Running(_) => RUNNING,
            apps::State::Failed => "failed",
        };
        view(name, state, live.version)
    });
    Json(json!({ "apps": apps.collect::<Vec<_>>() }))
}

async fn deploy<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Response, Refusal> {
    let name = name_of(&app)?;
    let archive = read_body(request.into_body(), LONGEST_UPLOAD, room, NO_ROOM).await?;
    let deployed = name.clone();
    let version = to_its_end(async move { Ok(deployments.deploy(deployed, archive).await?) });
    let answer = view(&name, RUNNING, version.await?);
    Ok((StatusCode::CREATED, Json(answer)).into_response())
}

async fn versions<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
) -> Result<Json<Value>, Refusal> {
    let name = name_of(&app)?;
    let versions = deployments.versions(&name).await.map_err(|error| {
        let problem = "the database of the server fails: it cannot give the versions now";
        database_failed(&error, problem)
    })?;
    let (live, kept) = versions.ok_or_else(|| no_app(&name))?;
    let kept = kept.iter().map(|kept| {
        json!({
            "version": kept.version.number(),
            "live": kept.version == live,
            "deployed_at": kept.deployed_at,
            "live_at": kept.live_at,
        })
    });
    Ok(Json(json!({ "deployments": kept.collect::<Vec<_>>() })))
}

/// The `version` of a body such as `{"version":3}`.
fn version_in(body: &[u8]) -> Option<Version> {
    let body: Value = serde_json::from_slice(body).ok()?;
    let number = body.get("version")?.as_u64()?;
    Version::new(u32::try_from(number).ok()?)
}

async fn roll_back<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Json<Value>, Refusal> {
    let name = name_of(&app)?;
    let body = read_body(request.into_body(), LONGEST_UPLOAD, room, NO_ROOM).await?;
    let version = version_in(body.as_ref()).ok_or_else(|| {
        let problem = r#"the body has to name a version, such as `{"version":3}`"#;
        Refusal(StatusCode::BAD_REQUEST, problem.to_owned())
    })?;
    let answer = view(&name, RUNNING, version);
    to_its_end(async move {
        let rolled_back = deployments.roll_back(&name, version).await;
        rolled_back.map_err(|problem| match problem {
            NotRolledBack::NoApp => no_app(&name),
            NotRolledBack::NoVersion => {
                let problem = format!("there is no version {version} of `{name}`");
                Refusal(StatusCode::NOT_FOUND, problem)
            }
            NotRolledBack::NotDeployed(problem) => problem.into(),
        })
    })
    .await?;
    Ok(Json(answer))
}

async fn remove<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
) -> Result<StatusCode, Refusal> {
    let name = name_of(&app)?;
    let removed = name.clone();
    let removed = to_its_end(async move { Ok(deployments.remove(&removed).await?) });
    if !removed.await? {
        return Err(no_app(&name));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Also when the client goes away, which would stop it between the store and the running apps.
async fn to_its_end<T: Send + 'static>(
    change: impl Future<Output = Result<T, Refusal>> + Send + 'static,
) -> Result<T, Refusal> {
    let change = tokio::spawn(change).await;
    change.unwrap_or_else(|error| {
        Err(Refusal(
            StatusCode::INTERNAL_SERVER_ERROR,
            error.to_string(),
        ))
    })
}
