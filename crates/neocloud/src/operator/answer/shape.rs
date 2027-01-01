//! Tells the result of an operation from other JSON that comes with the same status, such as the error of a proxy.
//!
//! Fields that this does not know are fine, because a newer server can have more. Only an `error` is never part of a result.

use serde_json::Value;
use url::form_urlencoded;

use crate::{
    app::{Name, Version},
    http::path_of,
    invoke::version_of,
    operator::{Action, Operation},
};

/// Whether the answer has all that the server says after this operation, about what was asked for. It can still name a problem.
pub fn is_result(operation: &Operation, answer: &Value) -> bool {
    if answer.get("error").is_some() {
        return false;
    }
    let Operation::App(name, action) = operation else {
        return has_list(answer, "apps", is_any_app);
    };
    match action {
        Action::Status => {
            is_app(answer, name) && has(answer, "problem", |it| it.is_null() || is_log_entry(it))
        }
        Action::Deploy(_) => is_running(answer, name),
        Action::RollBack(version) => {
            is_running(answer, name) && version_in(answer) == Some(*version)
        }
        Action::History => has_list(answer, "deployments", is_deployment),
        Action::Logs(_) => has_list(answer, "logs", is_log_entry),
        Action::Access => is_access(answer, name),
        Action::Set { field, key } => {
            let kind = if *field == "secrets" {
                "secret"
            } else {
                "plain"
            };
            is_access(answer, name) && answer["settings"][key.as_str()] == kind
        }
        Action::Unset(key) => {
            is_access(answer, name) && answer["settings"].get(key.as_str()).is_none()
        }
        // It has no content.
        Action::Remove => answer.is_null(),
        // None of these names the app.
        Action::Source | Action::Sync => is_source(answer),
        Action::SetSource(body) => {
            let fields = ["repository", "asset", "automatic", "pinned"];
            is_source(answer)
                && fields.iter().all(|field| answer[*field] == body[*field])
                && (body["resume"] != true || answer["paused"] == false)
        }
        // The tag need not be there: an older release that is sent again changes nothing.
        Action::Push(query, _) => {
            let sent = form_urlencoded::parse(query.as_bytes());
            let mut source = sent.filter(|(field, _)| field != "tag");
            is_source(answer) && source.all(|(field, value)| answer[&*field] == *value)
        }
        // Then the candidate is the live release. [`is_promotion_of`] says whether it is the right one.
        Action::Promote => {
            is_source(answer)
                && answer["live"].is_string()
                && answer["candidate"].is_null()
                && answer["problem"].is_null()
        }
    }
}

/// Whether the release of this approval is live. The answer is a result of [`Action::Promote`].
pub fn is_promotion_of(approval: &Value, answer: &Value) -> bool {
    answer["repository"] == approval["repository"]
        && answer["asset"] == approval["asset"]
        && answer["live"] == approval["tag"]
}

/// Unlike with an index, a field that is missing is not `null`.
fn has(value: &Value, field: &str, is_right: impl FnOnce(&Value) -> bool) -> bool {
    value.get(field).is_some_and(is_right)
}

fn has_list(value: &Value, field: &str, is_right: impl Fn(&Value) -> bool) -> bool {
    has(value, field, |list| {
        list.as_array()
            .is_some_and(|list| list.iter().all(is_right))
    })
}

fn has_texts(value: &Value, fields: &[&str]) -> bool {
    fields
        .iter()
        .all(|field| has(value, field, Value::is_string))
}

fn has_flags(value: &Value, fields: &[&str]) -> bool {
    fields
        .iter()
        .all(|field| has(value, field, Value::is_boolean))
}

fn is_text_or_null(value: &Value) -> bool {
    value.is_string() || value.is_null()
}

fn version_in(value: &Value) -> Option<Version> {
    version_of(value.get("version")?)
}

fn is_any_app(value: &Value) -> bool {
    let name = value.get("name").and_then(Value::as_str);
    let name = name.and_then(|name| Name::new(name).ok());
    name.is_some_and(|name| is_app(value, &name))
}

fn is_app(value: &Value, name: &Name) -> bool {
    has(value, "name", |it| *it == name.to_string())
        && has(value, "path", |it| *it == path_of(name))
        && has_texts(value, &["state"])
        && version_in(value).is_some()
}

fn is_running(value: &Value, name: &Name) -> bool {
    is_app(value, name) && value["state"] == "running"
}

fn is_deployment(value: &Value) -> bool {
    version_in(value).is_some()
        && has_flags(value, &["live"])
        && has_texts(value, &["deployed_at", "live_at"])
}

fn is_log_entry(value: &Value) -> bool {
    has(value, "id", Value::is_u64)
        && has_texts(value, &["at", "level", "event", "message"])
        // The first deployment can have failed.
        && has(value, "version", |it| it.is_null() || version_of(it).is_some())
}

fn is_access(value: &Value, name: &Name) -> bool {
    let lists = ["requested", "granted", "unmet", "unused"];
    has(value, "name", |it| *it == name.to_string())
        && version_in(value).is_some()
        && has_texts(value, &["state"])
        && has_flags(value, &["pending"])
        && has(value, "problem", is_text_or_null)
        && lists
            .iter()
            .all(|list| has_list(value, list, Value::is_string))
        && has(value, "settings", |settings| {
            settings
                .as_object()
                .is_some_and(|settings| settings.values().all(Value::is_string))
        })
}

fn is_source(value: &Value) -> bool {
    has_texts(value, &["repository", "asset"])
        && has_flags(value, &["automatic", "paused"])
        && ["pinned", "live", "problem"]
            .iter()
            .all(|field| has(value, field, is_text_or_null))
        && has(value, "candidate", |it| it.is_null() || is_candidate(it))
}

fn is_candidate(value: &Value) -> bool {
    has_texts(value, &["tag", "sha256"])
        && has_flags(value, &["approved"])
        && ["requested_grants", "new_grants", "held_for"]
            .iter()
            .all(|list| has_list(value, list, Value::is_string))
}
