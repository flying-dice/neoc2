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
        StatusCode,
        header::{AUTHORIZATION, WWW_AUTHENTICATE},
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use serde_json::{Value, json};
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;

use crate::{
    app::Name,
    apps,
    deployments::{Deployments, NotDeployed, NotStored, Store},
    http::{path_of, read_body},
};

/// More than a request to an app has, because only operators send these.
const LONGEST_UPLOAD: Duration = Duration::from_secs(300);
/// In bytes, of all uploads that are not deployed yet. No app takes of it, so none holds up a deployment.
const ROOM_FOR_UPLOADS: usize = 64 << 20;

pub fn router<S: Store>(deployments: Arc<Deployments<S>>, token: String) -> Router {
    let room_for_uploads = Arc::new(Semaphore::new(ROOM_FOR_UPLOADS));
    Router::new()
        .route("/api/apps", get(list))
        .route("/api/apps/{app}", delete(remove))
        .route("/api/apps/{app}/deployments", post(deploy))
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

impl From<NotStored> for Refusal {
    /// The details are for whoever has the server.
    fn from(problem: NotStored) -> Self {
        let (error, problem) = match problem {
            NotStored::Failed(error) => (
                error,
                "the database of the server fails: nothing has changed",
            ),
            NotStored::Unsure(error) => (
                error,
                "the database of the server did not confirm the change: deploy or remove the app again",
            ),
        };
        // Goes on if nobody can read it.
        let _ = writeln!(io::stderr(), "database: {error}");
        Self(StatusCode::INTERNAL_SERVER_ERROR, problem.to_owned())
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

fn name_of(app: &str) -> Result<Name, Refusal> {
    Name::new(app).map_err(|problem| Refusal(StatusCode::BAD_REQUEST, problem))
}

fn view(name: &Name, state: &str) -> Value {
    json!({ "name": name.to_string(), "path": path_of(name), "state": state })
}

const RUNNING: &str = "running";

async fn list<S: Store>(State(deployments): State<Arc<Deployments<S>>>) -> Json<Value> {
    let apps = deployments.apps.list();
    let apps = apps.iter().map(|(name, state)| {
        let state = match state {
            apps::State::Starting => "starting",
            apps::State::Running(_) => RUNNING,
            apps::State::Failed => "failed",
        };
        view(name, state)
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
    let no_room = "the server has no room for the upload now";
    let archive = read_body(request.into_body(), LONGEST_UPLOAD, room, no_room).await?;
    let answer = view(&name, RUNNING);
    to_its_end(async move { Ok(deployments.deploy(name, archive).await?) }).await?;
    Ok((StatusCode::CREATED, Json(answer)).into_response())
}

async fn remove<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
) -> Result<StatusCode, Refusal> {
    let name = name_of(&app)?;
    let removed = to_its_end(async move { Ok(deployments.remove(&name).await?) });
    if !removed.await? {
        let problem = format!("there is no app `{app}`");
        return Err(Refusal(StatusCode::NOT_FOUND, problem));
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
