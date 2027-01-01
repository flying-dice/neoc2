//! What operators reach with the server's token.

mod guarded;
mod releases;

use std::{
    io::{self, Write},
    sync::Arc,
    time::Duration,
};

use axum::{
    Extension, Json, Router,
    extract::{Path, Request, State},
    handler::Handler,
    http::{
        HeaderMap, Method, StatusCode, Uri,
        header::{AUTHORIZATION, CACHE_CONTROL, WWW_AUTHENTICATE},
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{MethodFilter, MethodRouter, any, on},
};
use serde_json::{Value, json};
use subtle::ConstantTimeEq;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::{
    access::{self, AccessChange},
    app::{App, Name, Version},
    apps::{self, AnyError, Revision},
    body::Body,
    deployments::{
        Deployments, KeptVersion, NotCreated, NotDeployed, NotReplaced, NotReviewed, NotRolledBack,
        NotStored, NotTested, NotThere, Review, Store, Tested,
    },
    feed,
    http::{LARGEST_BODY, path_of, read_body},
    invoke::{LARGEST_ANSWER, LARGEST_REQUEST, TestRequest, version_of},
    logs,
};

/// More than a request to an app has, because only operators send these.
const LONGEST_UPLOAD: Duration = Duration::from_secs(300);
const LONGEST_ACCESS_CHANGE: Duration = Duration::from_secs(30);
/// In bytes. All settings and secrets that an app may have fit, also if JSON escapes each character.
const LARGEST_ACCESS_CHANGE: usize = 2 << 20;
/// In bytes, of all uploads that are not deployed yet. No app takes of it, so none holds up a deployment.
const ROOM_FOR_UPLOADS: usize = 64 << 20;
const NO_ROOM: &str = "the server has no room for the upload now";
/// So many wait or are made at the same time. Together they take no more than half of [`ROOM_FOR_UPLOADS`].
const MOST_ACCESS_CHANGES: usize = 16;
/// A header. With `1`, what reads the apps, or the access or the source of one, also gives the revision.
const WANTS_REVISIONS: &str = "x-neocloud-revisions";
/// A header, with the revision of the app that [`replace`] takes the place of, or that something in [`guarded`] is for.
const REVISION: &str = "x-neocloud-revision";

/// With one permit for each of [`MOST_ACCESS_CHANGES`].
#[derive(Clone)]
struct AccessChanges(Arc<Semaphore>);

impl Default for AccessChanges {
    fn default() -> Self {
        Self(Arc::new(Semaphore::new(MOST_ACCESS_CHANGES)))
    }
}

/// A method and a path, with what answers them.
type Operation<S> = (Method, &'static str, MethodRouter<Arc<Deployments<S>>>);

fn operation<S: Store, H, T>(method: Method, path: &'static str, handler: H) -> Operation<S>
where
    H: Handler<T, Arc<Deployments<S>>>,
    T: 'static,
{
    let filter = MethodFilter::try_from(method.clone()).expect("axum knows the method");
    (method, path, on(filter, handler))
}

/// All that this server can do. Both its routes and what it says about itself come from here, so that they are the same.
fn operations<S: Store>() -> [Operation<S>; 29] {
    const APP: &str = "/api/apps/{app}";
    const ACCESS: &str = "/api/apps/{app}/access";
    const DEPLOYMENTS: &str = "/api/apps/{app}/deployments";
    const SOURCE: &str = "/api/apps/{app}/source";
    [
        operation(Method::GET, "/api/health", health::<S>),
        operation(Method::GET, "/api/capabilities", capabilities),
        operation(Method::GET, "/api/apps", list::<S>),
        operation(Method::GET, APP, look_at::<S>),
        operation(Method::DELETE, APP, remove::<S>),
        operation(Method::GET, DEPLOYMENTS, versions::<S>),
        operation(Method::POST, DEPLOYMENTS, deploy::<S>),
        operation(Method::POST, "/api/apps/{app}/create", create::<S>),
        operation(Method::POST, "/api/apps/{app}/replace", replace::<S>),
        operation(
            Method::GET,
            "/api/apps/{app}/deployments/{version}",
            look_at_version::<S>,
        ),
        operation(
            Method::GET,
            "/api/apps/{app}/deployments/{version}/code",
            read_code::<S>,
        ),
        operation(Method::POST, "/api/apps/{app}/rollback", roll_back::<S>),
        operation(Method::GET, "/api/apps/{app}/logs", read_logs::<S>),
        operation(Method::POST, "/api/apps/{app}/invoke", invoke::<S>),
        operation(
            Method::POST,
            "/api/apps/{app}/invoke-isolated",
            invoke_isolated::<S>,
        ),
        operation(Method::GET, ACCESS, review_access::<S>),
        operation(Method::POST, ACCESS, change_access::<S>),
        operation(Method::GET, SOURCE, releases::get_source::<S>),
        operation(Method::POST, SOURCE, releases::set_source::<S>),
        operation(Method::POST, "/api/apps/{app}/sync", releases::sync::<S>),
        operation(
            Method::POST,
            "/api/apps/{app}/preview",
            releases::preview::<S>,
        ),
        operation(
            Method::POST,
            "/api/apps/{app}/promote",
            releases::promote::<S>,
        ),
        operation(
            Method::DELETE,
            "/api/apps/{app}/guarded",
            guarded::remove::<S>,
        ),
        operation(
            Method::POST,
            "/api/apps/{app}/guarded/access",
            guarded::change_access::<S>,
        ),
        operation(
            Method::POST,
            "/api/apps/{app}/guarded/source",
            releases::set_source_seen::<S>,
        ),
        operation(
            Method::POST,
            "/api/apps/{app}/guarded/sync",
            releases::sync_seen::<S>,
        ),
        operation(
            Method::POST,
            "/api/apps/{app}/guarded/promote",
            releases::promote_seen::<S>,
        ),
        operation(
            Method::POST,
            "/api/apps/{app}/guarded/rollback",
            guarded::roll_back::<S>,
        ),
        operation(
            Method::POST,
            "/api/apps/{app}/guarded/invoke",
            guarded::invoke::<S>,
        ),
    ]
}

/// The names of [`operations`], such as `GET /api/apps`.
#[derive(Clone)]
struct Names(Arc<[String]>);

pub fn router<S: Store>(deployments: Arc<Deployments<S>>, token: String) -> Router {
    let room_for_uploads = Arc::new(Semaphore::new(ROOM_FOR_UPLOADS));
    let mut names = Vec::new();
    let mut router = Router::new();
    for (method, path, answer) in operations() {
        names.push(format!("{method} {path}"));
        router = router.route(path, answer);
    }
    router
        // Otherwise the apps would answer for these.
        .route("/api/", any(no_such_path))
        .route("/api/{*rest}", any(no_such_path))
        // Before the layers, so that they are around it too.
        .method_not_allowed_fallback(no_such_method)
        .layer(Extension(room_for_uploads))
        .layer(Extension(AccessChanges::default()))
        .layer(Extension(Names(names.into())))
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
        // The database works then, and the operator can do something about it.
        if let NotStored::Failed(error) = &problem
            && let Some(refusal) = error.downcast_ref::<feed::Refusal>()
        {
            let problem = format!("{refusal}: nothing has changed");
            return Self(StatusCode::CONFLICT, problem);
        }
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
            NotDeployed::DoesNotRun(not_serving) => {
                Self(StatusCode::UNPROCESSABLE_ENTITY, not_serving.problem)
            }
            NotDeployed::NotAllowed(problem) => {
                let problem = format!(
                    "{problem}. Nothing has changed. Operators change what an app gets with `POST /api/apps/NAME/access`"
                );
                Self(StatusCode::CONFLICT, problem)
            }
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
const STARTING: &str = "starting";
const FAILED: &str = "failed";

fn name_of_state(state: &apps::State) -> &'static str {
    match state {
        apps::State::Starting => STARTING,
        apps::State::Running(_) => RUNNING,
        apps::State::Failed => FAILED,
    }
}

fn no_version(name: &Name, version: Version) -> Refusal {
    let problem = format!("there is no version {version} of `{name}`");
    Refusal(StatusCode::NOT_FOUND, problem)
}

/// Always 200, since the server can answer. An app that has failed is no problem of the server.
async fn health<S: Store>(State(deployments): State<Arc<Deployments<S>>>) -> Json<Value> {
    let checked = deployments.check_store().await;
    let (status, database) = match checked {
        Ok(()) => ("ok", "ok"),
        Err(error) => {
            // Goes on if nobody can read it.
            let _ = writeln!(io::stderr(), "database: {error}");
            ("degraded", "failed")
        }
    };
    let apps = deployments.apps.list();
    let count = |wanted: &str| {
        let states = apps.iter().map(|(_, live)| name_of_state(&live.state));
        states.filter(|state| *state == wanted).count()
    };
    Json(json!({
        "status": status,
        "database": database,
        "apps": { RUNNING: count(RUNNING), STARTING: count(STARTING), FAILED: count(FAILED) },
    }))
}

/// A client hides what is not in here.
async fn capabilities(Extension(Names(operations)): Extension<Names>) -> Json<Value> {
    Json(json!({
        "operations": *operations,
        "server_version": env!("CARGO_PKG_VERSION"),
        "limits": {
            "upload_bytes": LARGEST_BODY,
            "log_entries": logs::MOST_ENTRIES,
            "test_request_bytes": LARGEST_REQUEST,
            "test_answer_bytes": LARGEST_ANSWER,
        },
    }))
}

fn wants_revisions(headers: &HeaderMap) -> bool {
    let wanted = headers.get(WANTS_REVISIONS);
    wanted.is_some_and(|wanted| wanted == "1")
}

/// `null` for an app that has no version yet.
fn with_revision(mut view: Value, revision: Option<Revision>) -> Json<Value> {
    view["revision"] = revision.map(|revision| revision.to_string()).into();
    Json(view)
}

/// The revisions only for who asks for them, so that the answer to others stays as it was.
async fn list<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    headers: HeaderMap,
) -> Json<Value> {
    let has_revisions = wants_revisions(&headers);
    let apps = deployments.apps.list();
    let apps = apps.iter().map(|(name, live)| {
        let mut view = view(name, name_of_state(&live.state), live.version);
        if has_revisions {
            view["revision"] = live.revision.to_string().into();
        }
        view
    });
    Json(json!({ "apps": apps.collect::<Vec<_>>() }))
}

/// Waits for no change and for no database, so that it also answers while one of them hangs.
async fn look_at<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
) -> Result<Json<Value>, Refusal> {
    let name = name_of(&app)?;
    let live = deployments.apps.get(&name).ok_or_else(|| no_app(&name))?;
    let mut answer = view(&name, name_of_state(&live.state), live.version);
    let problem = deployments.apps.logs.problem(&name);
    answer["problem"] = problem.map_or(Value::Null, |problem| problem.view());
    Ok(Json(answer))
}

/// Of its files only the paths and sizes, and of its manifest neither `vars` nor anything else that is a text of the app.
async fn look_at_version<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path((app, version)): Path<(String, String)>,
) -> Result<Json<Value>, Refusal> {
    let (kept, app, is_live) = inspect(&deployments, &app, &version).await?;
    let version = kept.version;
    let files = app.files.iter();
    let files = files.map(|(path, content)| json!({ "path": path, "bytes": content.len() }));
    let apis = app.manifest.as_ref().map(|manifest| manifest.apis());
    Ok(Json(json!({
        "version": version.number(),
        "live": is_live,
        "deployed_at": kept.deployed_at,
        "live_at": kept.live_at,
        "entry": app.entry(),
        "apis": apis,
        "files": files.collect::<Vec<_>>(),
    })))
}

/// The scripts of a version as they were deployed, and no other file. So no value of an operator is in them, and the `vars` of the manifest stay here.
/// Together they are no larger than an app may be. Nothing on the way may keep them.
async fn read_code<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path((app, version)): Path<(String, String)>,
) -> Result<Response, Refusal> {
    let (_, app, _) = inspect(&deployments, &app, &version).await?;
    let files = app.files.scripts().map(|(path, content)| {
        // A string in a script can have any bytes, but JSON cannot.
        json!({ "path": path, "source": String::from_utf8_lossy(content) })
    });
    let answer = json!({ "files": files.collect::<Vec<_>>() });
    Ok(([(CACHE_CONTROL, "no-store")], Json(answer)).into_response())
}

/// What [`Deployments::inspect`] finds for the texts of a path.
async fn inspect<S: Store>(
    deployments: &Deployments<S>,
    app: &str,
    version: &str,
) -> Result<(KeptVersion, App, bool), Refusal> {
    let name = name_of(app)?;
    let version = version.parse().ok().and_then(Version::new).ok_or_else(|| {
        let problem = "a version is a whole number from 1".to_owned();
        Refusal(StatusCode::BAD_REQUEST, problem)
    })?;
    let found = deployments.inspect(&name, version).await;
    found.map_err(|problem| {
        let problem_of_store = "the database of the server fails: it cannot give the version now";
        not_there(problem, &name, Some(version), problem_of_store)
    })
}

/// `version` is the one that was asked for, and `problem_of_store` what to say if nobody knows.
fn not_there(
    problem: NotThere,
    name: &Name,
    version: Option<Version>,
    problem_of_store: &str,
) -> Refusal {
    match (problem, version) {
        (NotThere::Unknown(error), _) => database_failed(&error, problem_of_store),
        (NotThere::NoVersion, Some(version)) => no_version(name, version),
        // Without its live version, the app is being removed.
        (NotThere::NoVersion, None) | (NotThere::NoApp, _) => no_app(name),
    }
}

/// Also of an app that is not there because its first deployment has failed.
async fn read_logs<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    uri: Uri,
) -> Result<Json<Value>, Refusal> {
    let name = name_of(&app)?;
    let limit = limit_in(uri.query().unwrap_or_default()).ok_or_else(|| {
        let most = logs::MOST_ENTRIES;
        let problem = format!("`limit` has to be a whole number from 1 to {most}");
        Refusal(StatusCode::BAD_REQUEST, problem)
    })?;
    let entries = deployments.apps.logs.read(&name, limit);
    if entries.is_none() && deployments.apps.get(&name).is_none() {
        return Err(no_app(&name));
    }
    let entries = entries.unwrap_or_default();
    let entries = entries.iter().map(logs::Entry::view);
    Ok(Json(json!({ "logs": entries.collect::<Vec<_>>() })))
}

/// How many entries a query asks for, such as `limit=10`. All of them without it.
fn limit_in(query: &str) -> Option<usize> {
    let mut fields = url::form_urlencoded::parse(query.as_bytes());
    let Some((_, limit)) = fields.find(|(name, _)| name == "limit") else {
        return Some(logs::MOST_ENTRIES);
    };
    let limit = limit.parse::<usize>().ok()?;
    (1..=logs::MOST_ENTRIES).contains(&limit).then_some(limit)
}

/// The answer is 200 whenever the test was made, and has what came of it. If the client goes away, the test ends.
async fn invoke<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Json<Value>, Refusal> {
    let name = name_of(&app)?;
    let request = read_test(&name, room, request).await?;
    let tested = deployments.to_test(&name, request.version).await;
    answer_to_test(&name, request, tested).await
}

/// Like [`invoke`], but only to an instance that runs for this test alone. So its version has to be named, and must not be the live one.
async fn invoke_isolated<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Json<Value>, Refusal> {
    let name = name_of(&app)?;
    let request = read_test(&name, room, request).await?;
    let version = request.version.ok_or_else(|| {
        let problem = "an isolated test has to name its `version`".to_owned();
        Refusal(StatusCode::BAD_REQUEST, problem)
    })?;
    let tested = deployments.to_test_apart(&name, version).await;
    answer_to_test(&name, request, tested).await
}

async fn read_test(
    name: &Name,
    room: Arc<Semaphore>,
    request: Request,
) -> Result<TestRequest, Refusal> {
    let body = read_body(request.into_body(), LONGEST_UPLOAD, room, NO_ROOM).await?;
    if body.content.len() > LARGEST_REQUEST {
        let size = LARGEST_REQUEST >> 20;
        let problem = format!("a test request has more than {size} MiB");
        return Err(Refusal(StatusCode::PAYLOAD_TOO_LARGE, problem));
    }
    let request = TestRequest::parse(name, body.as_ref());
    request.map_err(|problem| Refusal(StatusCode::BAD_REQUEST, problem))
}

async fn answer_to_test(
    name: &Name,
    request: TestRequest,
    tested: Result<Tested, NotTested>,
) -> Result<Json<Value>, Refusal> {
    let wanted = request.version;
    let (mut answer, version, is_live) = match tested {
        Ok(tested) => (
            request.send(&tested.app).await,
            tested.version,
            tested.is_live,
        ),
        Err(NotTested::DoesNotRun {
            version,
            is_live,
            failure,
        }) => {
            let answer = json!({ "outcome": "not_started", "problem": failure.view() });
            (answer, version, is_live)
        }
        Err(NotTested::Busy) => {
            let problem = "another version is tested now".to_owned();
            return Err(Refusal(StatusCode::SERVICE_UNAVAILABLE, problem));
        }
        Err(NotTested::Starting) => {
            let problem = "the app has not started yet: send it again later".to_owned();
            return Err(Refusal(StatusCode::SERVICE_UNAVAILABLE, problem));
        }
        Err(NotTested::Live) => {
            let problem = "this version is live, so it cannot be tested in isolation".to_owned();
            return Err(Refusal(StatusCode::CONFLICT, problem));
        }
        Err(NotTested::NotLive) => {
            let problem = "this tests only the live version: leave out `version`".to_owned();
            return Err(Refusal(StatusCode::BAD_REQUEST, problem));
        }
        Err(NotTested::NotAllowed(problem)) => return Err(NotDeployed::NotAllowed(problem).into()),
        Err(NotTested::NotThere(problem)) => {
            let problem_of_store =
                "the database of the server fails: it cannot start the version now";
            return Err(not_there(problem, name, wanted, problem_of_store));
        }
    };
    answer["version"] = json!(version.number());
    answer["live"] = json!(is_live);
    Ok(Json(answer))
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

/// Like [`deploy`], but never in place of something that is there.
async fn create<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Response, Refusal> {
    let name = name_of(&app)?;
    let archive = read_body(request.into_body(), LONGEST_UPLOAD, room, NO_ROOM).await?;
    let created = name.clone();
    let version = to_its_end(async move {
        let version = deployments.create(created.clone(), archive).await;
        version.map_err(|problem| match problem {
            NotCreated::Taken => {
                let problem = format!("the name `{created}` is taken: nothing has changed");
                Refusal(StatusCode::CONFLICT, problem)
            }
            NotCreated::NotDeployed(problem) => problem.into(),
        })
    });
    let answer = view(&name, RUNNING, version.await?);
    Ok((StatusCode::CREATED, Json(answer)).into_response())
}

/// Like [`deploy`], but only in place of the app as the client has seen it.
async fn replace<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Response, Refusal> {
    let name = name_of(&app)?;
    let seen = seen_in(request.headers())?;
    let archive = read_body(request.into_body(), LONGEST_UPLOAD, room, NO_ROOM).await?;
    let replaced = name.clone();
    let version = to_its_end(async move {
        let version = deployments.replace(replaced.clone(), seen, archive).await;
        version.map_err(|problem| match problem {
            NotReplaced::Changed => {
                let problem =
                    format!("`{replaced}` is not the app that was seen: nothing has changed");
                Refusal(StatusCode::CONFLICT, problem)
            }
            NotReplaced::NotDeployed(problem) => problem.into(),
        })
    });
    let answer = view(&name, RUNNING, version.await?);
    Ok((StatusCode::CREATED, Json(answer)).into_response())
}

/// The revision that a request has to name.
fn seen_in(headers: &HeaderMap) -> Result<Revision, Refusal> {
    revision_in(headers).ok_or_else(|| {
        let problem = "the header `X-NeoCloud-Revision` has to be the `revision` of the app";
        Refusal(StatusCode::BAD_REQUEST, problem.to_owned())
    })
}

/// `None` also if there is more than one.
fn revision_in(headers: &HeaderMap) -> Option<Revision> {
    let mut sent = headers.get_all(REVISION).iter();
    let revision = Revision::parse(sent.next()?.as_bytes())?;
    sent.next().is_none().then_some(revision)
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
    version_of(body.get("version")?)
}

/// The version that a rollback is to.
async fn read_version(room: Arc<Semaphore>, request: Request) -> Result<Version, Refusal> {
    let body = read_body(request.into_body(), LONGEST_UPLOAD, room, NO_ROOM).await?;
    version_in(body.as_ref()).ok_or_else(|| {
        let problem = r#"the body has to name a version, such as `{"version":3}`"#;
        Refusal(StatusCode::BAD_REQUEST, problem.to_owned())
    })
}

fn not_rolled_back(name: &Name, version: Version, problem: NotRolledBack) -> Refusal {
    match problem {
        NotRolledBack::NoApp => no_app(name),
        NotRolledBack::NoVersion => no_version(name, version),
        NotRolledBack::NotDeployed(problem) => problem.into(),
    }
}

async fn roll_back<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Json<Value>, Refusal> {
    let name = name_of(&app)?;
    let version = read_version(room, request).await?;
    let answer = view(&name, RUNNING, version);
    to_its_end(async move {
        let rolled_back = deployments.roll_back(&name, version).await;
        rolled_back.map_err(|problem| not_rolled_back(&name, version, problem))
    })
    .await?;
    Ok(Json(answer))
}

fn view_of_access(name: &Name, review: &Review) -> Value {
    let mut view = access::view(&review.report);
    view["name"] = name.to_string().into();
    view["version"] = review.version.number().into();
    view["state"] = name_of_state(&review.state).into();
    view["problem"] = match &review.problem {
        None => Value::Null,
        Some(NotDeployed::DoesNotRun(not_serving)) => not_serving.problem.as_str().into(),
        Some(NotDeployed::NotAllowed(problem)) => problem.to_string().into(),
        // The details are in the log of the server.
        Some(NotDeployed::NotStored(_)) => "the database of the server fails".into(),
    };
    view
}

fn not_reviewed(name: &Name, problem: NotReviewed) -> Refusal {
    match problem {
        NotReviewed::NoApp => no_app(name),
        NotReviewed::Refused(problem) => {
            Refusal(StatusCode::UNPROCESSABLE_ENTITY, problem.to_string())
        }
        NotReviewed::NotStored(problem) => problem.into(),
    }
}

async fn review_access<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, Refusal> {
    let name = name_of(&app)?;
    let has_revision = wants_revisions(&headers);
    // It can keep the first policy of an app from before there were any.
    to_its_end(async move {
        let review = deployments.review_access(&name).await;
        let review = review.map_err(|problem| not_reviewed(&name, problem))?;
        let view = view_of_access(&name, &review);
        if has_revision {
            return Ok(with_revision(view, Some(review.revision)));
        }
        Ok(Json(view))
    })
    .await
}

/// With the body, whose room is taken for as long as the change is there.
async fn read_access_change(
    room: Arc<Semaphore>,
    request: Request,
) -> Result<(Body, AccessChange), Refusal> {
    let body = read_body(request.into_body(), LONGEST_ACCESS_CHANGE, room, NO_ROOM).await?;
    if body.content.len() > LARGEST_ACCESS_CHANGE {
        let problem = format!("the body has more than {} MiB", LARGEST_ACCESS_CHANGE >> 20);
        return Err(Refusal(StatusCode::PAYLOAD_TOO_LARGE, problem));
    }
    let change = AccessChange::parse(body.as_ref());
    let change = change.map_err(|problem| Refusal(StatusCode::BAD_REQUEST, problem))?;
    Ok((body, change))
}

fn place_of(AccessChanges(places): AccessChanges) -> Result<OwnedSemaphorePermit, Refusal> {
    places.try_acquire_owned().map_err(|_| {
        let problem = "too many access changes wait: send it again later".to_owned();
        Refusal(StatusCode::SERVICE_UNAVAILABLE, problem)
    })
}

/// Also succeeds if the app does not run with the change, which is kept. The `state` and the `problem` of the answer say so.
async fn change_access<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    Extension(places): Extension<AccessChanges>,
    request: Request,
) -> Result<Json<Value>, Refusal> {
    let name = name_of(&app)?;
    let (mut body, change) = read_access_change(room, request).await?;
    if let Err(problem) = change.check() {
        let problem = match deployments.apps.get(&name) {
            Some(_) => NotReviewed::Refused(problem),
            None => NotReviewed::NoApp,
        };
        return Err(not_reviewed(&name, problem));
    }
    let place = place_of(places)?;
    // `change` has copies of its texts, which take up the room of the body from here on.
    body.content = Vec::new();
    to_its_end(async move {
        let review = deployments.change_access(&name, &change).await;
        // In this order, so that the room is free only once the texts are gone. They wait here also without their client.
        drop((change, body, place));
        let review = review.map_err(|problem| not_reviewed(&name, problem))?;
        Ok(Json(view_of_access(&name, &review)))
    })
    .await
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use axum::body::{Body, to_bytes};
    use hyper::service::Service;
    use hyper_util::service::TowerToHyperService;
    use tokio::{task::yield_now, time::timeout};

    use super::*;
    use crate::{
        apps::Apps, deployments::KeptRelease, feed::Feed, github::Source, kv_store::KvStore,
        manifest::LONGEST_VAR, policy::Policy,
    };

    /// Each load waits for a permit, and then finds nothing. Access changes ask for no more than that.
    struct Held(Arc<Semaphore>);

    impl Store for Held {
        async fn check(&self) -> Result<(), AnyError> {
            unreachable!()
        }

        async fn save(
            &self,
            _: &App,
            _: &Policy,
            _: Option<(&Feed, &Source, &str)>,
        ) -> Result<Version, NotStored> {
            unreachable!()
        }

        async fn make_live(&self, _: &App, _: Version, _: &Policy) -> Result<(), NotStored> {
            unreachable!()
        }

        async fn live(&self) -> Result<Vec<(Name, Version)>, AnyError> {
            unreachable!()
        }

        async fn load(&self, _: &Name, _: Version) -> Result<Option<App>, AnyError> {
            let _permit = self.0.acquire().await?;
            Ok(None)
        }

        async fn versions(&self, _: &Name) -> Result<Vec<KeptVersion>, AnyError> {
            unreachable!()
        }

        async fn version_release(
            &self,
            _: &Name,
            _: Version,
        ) -> Result<Option<KeptRelease>, AnyError> {
            unreachable!()
        }

        async fn policy(&self, _: &Name) -> Result<Option<Policy>, AnyError> {
            unreachable!()
        }

        async fn put_policy(&self, _: &Name, _: &mut Policy) -> Result<(), NotStored> {
            unreachable!()
        }

        async fn feed(&self, _: &Name) -> Result<Option<(Feed, Option<Vec<u8>>)>, AnyError> {
            unreachable!()
        }

        async fn put_feed(&self, _: &Name, _: &Feed, _: Option<&[u8]>) -> Result<(), NotStored> {
            unreachable!()
        }

        async fn remove(&self, _: &Name) -> Result<bool, NotStored> {
            unreachable!()
        }
    }

    async fn until_free(places: &Semaphore, count: usize) {
        let free = async {
            while places.available_permits() != count {
                yield_now().await;
            }
        };
        let free = timeout(Duration::from_secs(5), free).await;
        free.expect("the places do not become free or taken");
    }

    #[tokio::test]
    async fn access_changes_that_wait_keep_their_room_and_have_a_limit() {
        let release = Arc::new(Semaphore::new(0));
        let apps = Arc::new(Apps::new(1, 0, None, KvStore::in_memory()));
        let shop = Name::new("shop").unwrap();
        apps.set(shop, Version::FIRST, apps::State::Failed);
        let deployments = Arc::new(Deployments::new(apps, Held(release.clone()), None));
        let room = Arc::new(Semaphore::new(ROOM_FOR_UPLOADS));
        let changes = AccessChanges::default();
        let places = changes.0.clone();
        let send = |app: &str, body: &str| {
            change_access(
                State(deployments.clone()),
                Path(app.to_owned()),
                Extension(room.clone()),
                Extension(changes.clone()),
                Request::new(body.to_owned().into()),
            )
        };
        let refusal = async |app: &str, body: &str| {
            let answer = timeout(Duration::from_secs(5), send(app, body)).await;
            let Err(Refusal(status, _)) = answer.expect("it waits for its turn") else {
                panic!("the change is made");
            };
            status
        };

        let body = r#"{ "settings": { "A": "pears" } }"#;
        let mut clients = Vec::new();
        for count in 1..=MOST_ACCESS_CHANGES {
            clients.push(tokio::spawn(send("shop", body)));
            until_free(&places, MOST_ACCESS_CHANGES - count).await;
        }
        let taken = || ROOM_FOR_UPLOADS - room.available_permits();
        assert_eq!(taken(), MOST_ACCESS_CHANGES * body.len());
        for client in clients {
            client.abort();
            assert!(client.await.is_err_and(|error| error.is_cancelled()));
        }
        assert_eq!(places.available_permits(), 0);
        assert_eq!(taken(), MOST_ACCESS_CHANGES * body.len());

        let too_many = refusal("shop", body).await;
        assert_eq!(too_many, StatusCode::SERVICE_UNAVAILABLE);
        // What can never be made needs no place to be refused.
        let long = "a".repeat(LONGEST_VAR + 1);
        let long = json!({ "secrets": { "A": long } }).to_string();
        let too_long = refusal("shop", &long).await;
        assert_eq!(too_long, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(refusal("blog", &long).await, StatusCode::NOT_FOUND);
        assert_eq!(taken(), MOST_ACCESS_CHANGES * body.len());

        release.add_permits(1);
        until_free(&places, MOST_ACCESS_CHANGES).await;
        assert_eq!(taken(), 0);
        // There is a place again. The store does not have the app.
        assert_eq!(refusal("shop", body).await, StatusCode::NOT_FOUND);
    }

    /// Clients offer the conditional operations only if they are named here.
    #[tokio::test]
    async fn the_capabilities_name_each_operation_once() {
        let apps = Arc::new(Apps::new(1, 0, None, KvStore::in_memory()));
        let store = Held(Arc::new(Semaphore::new(0)));
        let deployments = Arc::new(Deployments::new(apps, store, None));
        let service = TowerToHyperService::new(router(deployments, "token".to_owned()));
        let request = Request::get("/api/capabilities")
            .header(AUTHORIZATION, "Bearer token")
            .body(Body::empty())
            .unwrap();
        let answer = service.call(request).await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK);
        let answer = to_bytes(answer.into_body(), 1 << 14).await.unwrap();
        let answer: Value = serde_json::from_slice(&answer).unwrap();
        let names = answer["operations"].as_array().unwrap();
        let names: BTreeSet<_> = names.iter().map(|name| name.as_str().unwrap()).collect();
        assert_eq!(names.len(), 29);
        for name in [
            "POST /api/apps/{app}/deployments",
            "POST /api/apps/{app}/create",
            "POST /api/apps/{app}/replace",
            "POST /api/apps/{app}/invoke",
            "POST /api/apps/{app}/invoke-isolated",
            "DELETE /api/apps/{app}/guarded",
            "POST /api/apps/{app}/guarded/access",
            "POST /api/apps/{app}/guarded/source",
            "POST /api/apps/{app}/guarded/sync",
            "POST /api/apps/{app}/guarded/promote",
            "POST /api/apps/{app}/guarded/rollback",
            "POST /api/apps/{app}/guarded/invoke",
        ] {
            assert!(names.contains(name), "{name}");
        }
    }

    /// As the server has them, all together.
    #[tokio::test]
    async fn everyone_gets_the_console_and_only_the_token_gets_the_api() {
        let apps = Arc::new(Apps::new(1, 0, None, KvStore::in_memory()));
        let store = Held(Arc::new(Semaphore::new(0)));
        let deployments = Arc::new(Deployments::new(apps.clone(), store, None));
        let router = crate::router(deployments, "token".to_owned(), apps).unwrap();
        let service = TowerToHyperService::new(router);
        for (method, path, token, expected) in [
            ("GET", "/console/", None, 200),
            ("HEAD", "/console/", None, 200),
            ("GET", "/console", None, 308),
            ("GET", "/console/p/shop/logs", None, 200),
            ("GET", "/console/assets/no.js", None, 404),
            ("GET", "/console/api/apps", None, 404),
            ("GET", "/console/api/apps", Some("token"), 404),
            ("POST", "/console/", Some("token"), 405),
            ("GET", "/api/apps", None, 401),
            ("GET", "/api/apps", Some("other"), 401),
            ("GET", "/api/apps", Some("token"), 200),
            ("GET", "/api/capabilities", None, 401),
            ("GET", "/api/apps/shop/deployments/1/code", None, 401),
            ("POST", "/api/apps/shop/create", None, 401),
            ("POST", "/api/apps/shop/replace", None, 401),
            ("POST", "/api/apps/shop/invoke-isolated", None, 401),
            ("DELETE", "/api/apps/shop/guarded", None, 401),
            ("DELETE", "/api/apps/shop/guarded", Some("token"), 400),
            ("POST", "/api/apps/shop/guarded/access", None, 401),
            (
                "GET",
                "/api/apps/shop/deployments/1/code",
                Some("token"),
                404,
            ),
            ("GET", "/api/no", None, 401),
            ("GET", "/", None, 404),
            ("GET", "/consoles/", None, 404),
            ("GET", "/apps/console/", None, 404),
        ] {
            let mut request = Request::builder().method(method).uri(path);
            if let Some(token) = token {
                request = request.header(AUTHORIZATION, format!("Bearer {token}"));
            }
            let request = request.body(Body::empty()).unwrap();
            let status = service.call(request).await.unwrap().status();
            assert_eq!(status.as_u16(), expected, "{method} {path} {token:?}");
        }
    }
}
