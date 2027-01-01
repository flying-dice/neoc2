//! What operators do with an app only as they have seen it. Each request names the revision, and nothing happens if the app has another one by then.
//!
//! What they do with its releases in this way is in [`super::releases`].

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use super::{
    AccessChanges, RUNNING, Refusal, answer_to_test, name_of, not_reviewed, not_rolled_back,
    place_of, read_access_change, read_test, read_version, seen_in, to_its_end, view,
    view_of_access, with_revision,
};
use crate::deployments::{Deployments, NotMade, NotReviewed, Store};

pub(super) enum NotDone {
    /// Its `code` tells a client to look at the app again.
    Stale,
    Refused(Refusal),
}

impl From<Refusal> for NotDone {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl<E: Into<Refusal>> From<NotMade<E>> for NotDone {
    fn from(problem: NotMade<E>) -> Self {
        match problem {
            NotMade::Changed => Self::Stale,
            NotMade::Failed(problem) => Self::Refused(problem.into()),
        }
    }
}

impl IntoResponse for NotDone {
    fn into_response(self) -> Response {
        match self {
            Self::Stale => {
                let problem = "the app is not as it was seen: nothing has changed";
                let body = json!({ "code": "stale_revision", "error": problem });
                (StatusCode::CONFLICT, Json(body)).into_response()
            }
            Self::Refused(refusal) => refusal.into_response(),
        }
    }
}

/// Like [`to_its_end`].
pub(super) async fn done_to_its_end<T: Send + 'static>(
    change: impl Future<Output = Result<T, NotDone>> + Send + 'static,
) -> Result<T, NotDone> {
    to_its_end(async move { Ok(change.await) }).await?
}

pub(super) async fn remove<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, NotDone> {
    let name = name_of(&app)?;
    let seen = seen_in(&headers)?;
    done_to_its_end(async move {
        deployments.remove_seen(&name, seen).await?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}

pub(super) async fn change_access<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    Extension(places): Extension<AccessChanges>,
    request: Request,
) -> Result<Json<Value>, NotDone> {
    let name = name_of(&app)?;
    let seen = seen_in(request.headers())?;
    let (mut body, change) = read_access_change(room, request).await?;
    if let Err(problem) = change.check() {
        if !deployments.is_seen(&name, seen) {
            return Err(NotDone::Stale);
        }
        return Err(not_reviewed(&name, NotReviewed::Refused(problem)).into());
    }
    let place = place_of(places)?;
    // As for a change that names no revision.
    body.content = Vec::new();
    done_to_its_end(async move {
        let review = deployments.change_access_seen(&name, seen, &change).await;
        drop((change, body, place));
        let review = review.map_err(|problem| problem.map(|it| not_reviewed(&name, it)))?;
        let view = view_of_access(&name, &review);
        Ok(with_revision(view, Some(review.revision)))
    })
    .await
}

pub(super) async fn roll_back<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Json<Value>, NotDone> {
    let name = name_of(&app)?;
    let seen = seen_in(request.headers())?;
    let version = read_version(room, request).await?;
    done_to_its_end(async move {
        let rolled_back = deployments.roll_back_seen(&name, seen, version).await;
        rolled_back.map_err(|problem| problem.map(|it| not_rolled_back(&name, version, it)))?;
        Ok(Json(view(&name, RUNNING, version)))
    })
    .await
}

/// Only to the live version. If the client goes away, the test ends.
pub(super) async fn invoke<S: Store>(
    State(deployments): State<Arc<Deployments<S>>>,
    Path(app): Path<String>,
    Extension(room): Extension<Arc<Semaphore>>,
    request: Request,
) -> Result<Json<Value>, NotDone> {
    let name = name_of(&app)?;
    let seen = seen_in(request.headers())?;
    let request = read_test(&name, room, request).await?;
    let tested = deployments.to_test_seen(&name, seen, request.version);
    let tested = match tested.await {
        Ok(tested) => Ok(tested),
        Err(NotMade::Failed(problem)) => Err(problem),
        Err(NotMade::Changed) => return Err(NotDone::Stale),
    };
    Ok(answer_to_test(&name, request, tested).await?)
}
