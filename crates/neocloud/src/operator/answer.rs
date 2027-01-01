//! What an answer of the server means for the one who gave the command.
//!
//! The client has refused each answer that repeats the token or a submitted value.

use serde_json::Value;

use super::{Action, Operation};
use crate::TOKEN_VARIABLE;

const UNSURE: &str =
    "The change may have been made: look at what the server has before you send it again";

/// Gives the line to print.
pub fn check(operation: &Operation, status: u16, answer: &Value) -> Result<String, String> {
    let success = match operation {
        Operation::App(_, Action::Deploy(_)) => 201,
        Operation::App(_, Action::Remove) => 204,
        _ => 200,
    };
    if status != success {
        return Err(refusal(operation, status));
    }
    if matches!(operation, Operation::App(_, Action::Remove)) {
        return Ok(r#"{"removed":true}"#.to_owned());
    }
    if !answer.is_object() {
        let problem = "the server answered with something that is no JSON object";
        return Err(with_doubt(operation, problem));
    }
    match operation {
        Operation::App(_, Action::Sync | Action::Push(..)) => check_sync(answer)?,
        Operation::App(name, Action::Set { .. } | Action::Unset(_)) => {
            let is_applied = answer["state"] == "running"
                && answer["pending"] == false
                && answer.get("problem") == Some(&Value::Null);
            if !is_applied {
                return Err(format!(
                    "the change is kept, but the app does not run with it: see `neocloud access {name}` and `neocloud logs {name}`"
                ));
            }
        }
        _ => {}
    }
    Ok(answer.to_string())
}

/// A sync succeeds for the server also if it has only noted what is wrong with the release.
fn check_sync(answer: &Value) -> Result<(), String> {
    let problem = match answer.get("problem") {
        Some(Value::Null) => return Ok(()),
        Some(Value::String(problem)) => match problem.as_str() {
            "sync_failed" => "the release could not be fetched",
            "bad_archive" => "the archive of the release is no app that the server can run",
            "tag_replaced" => "the tag of the release came before with another content",
            "did_not_start" => "the release did not start",
            _ => "the release has a problem that this version does not know",
        },
        _ => "the server does not say whether the release has a problem",
    };
    Err(problem.to_owned())
}

/// Never with what the server says, which can have anything in it.
fn refusal(operation: &Operation, status: u16) -> String {
    let (name, action) = match operation {
        Operation::List => (String::new(), None),
        Operation::App(name, action) => (name.to_string(), Some(action)),
    };
    match status {
        400 => "the server does not take this request".to_owned(),
        401 | 403 => format!("the server refuses access: check {TOKEN_VARIABLE}"),
        404 => match action {
            None => "the server has no list of apps".to_owned(),
            Some(Action::RollBack(version)) => {
                format!("unknown version: there is no version {version} of `{name}`, or no such app")
            }
            Some(
                Action::Source
                | Action::SetSource(_)
                | Action::Sync
                | Action::Push(..)
                | Action::Promote,
            ) => format!("`{name}` has no source of releases, or the server cannot follow any"),
            Some(_) => format!("there is no app `{name}`"),
        },
        405 => "the server has no such operation".to_owned(),
        408 => "the request took too long to arrive".to_owned(),
        409 => format!(
            "the server refuses this for the app as it is now: see `neocloud access {name}`, and `neocloud source {name}` if it follows releases"
        ),
        413 => "the request is too large for the server".to_owned(),
        422 => match action {
            Some(Action::Set { .. } | Action::Unset(_)) => {
                "the server refuses the change: there are too many settings, a secret would become a plain setting, or the server has no key for secrets"
                    .to_owned()
            }
            Some(Action::Promote) => format!(
                "the release did not start, or `grant` is not what it asks for: see `neocloud source {name}`"
            ),
            _ => format!("the app does not run, or this is no app: see `neocloud logs {name}`"),
        },
        503 => "the server is busy: try it again later".to_owned(),
        _ => with_doubt(
            operation,
            &format!("the server answered with the status {status}"),
        ),
    }
}

fn with_doubt(operation: &Operation, problem: &str) -> String {
    if operation.is_change() {
        format!("{problem}\n{UNSURE}")
    } else {
        problem.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::app::{Name, Version};

    fn of(action: Action) -> Operation {
        Operation::App(Name::new("shop").unwrap(), action)
    }

    fn set() -> Operation {
        of(Action::Set {
            field: "secrets",
            key: "API_KEY".to_owned(),
        })
    }

    #[test]
    fn a_success_is_one_line_of_json() {
        let list = check(&Operation::List, 200, &json!({ "apps": [] }));
        assert_eq!(list.as_deref(), Ok(r#"{"apps":[]}"#));
        let removed = check(&of(Action::Remove), 204, &Value::Null);
        assert_eq!(removed.as_deref(), Ok(r#"{"removed":true}"#));
        let deploy = of(Action::Deploy("shop".into()));
        assert!(check(&deploy, 201, &json!({ "version": 1 })).is_ok());
        // Neither is the answer of this server.
        assert!(check(&deploy, 200, &json!({})).is_err());
        assert!(check(&Operation::List, 200, &Value::Null).is_err());
    }

    #[test]
    fn a_refusal_says_what_is_wrong() {
        let rollback = || of(Action::RollBack(Version::new(7).unwrap()));
        let unknown = "unknown version: there is no version 7 of `shop`";
        for (operation, status, part) in [
            (Operation::List, 401, "refuses access"),
            (Operation::List, 403, "refuses access"),
            (rollback(), 404, unknown),
            (of(Action::Status), 404, "there is no app `shop`"),
            (of(Action::Sync), 404, "no source"),
            (rollback(), 409, "neocloud access shop"),
            (rollback(), 502, UNSURE),
            (set(), 302, UNSURE),
        ] {
            let problem = check(&operation, status, &Value::Null).unwrap_err();
            assert!(problem.contains(part), "{status}: {problem}");
        }
        let problem = check(&Operation::List, 500, &Value::Null).unwrap_err();
        assert!(!problem.contains(UNSURE), "{problem}");
    }

    #[test]
    fn a_sync_with_a_problem_fails() {
        let sync = |answer: Value| check(&of(Action::Sync), 200, &answer);
        assert!(sync(json!({ "live": "v1", "problem": null })).is_ok());
        let failed = sync(json!({ "problem": "did_not_start" })).unwrap_err();
        assert!(failed.contains("did not start"), "{failed}");
        for answer in [
            json!({ "problem": "pears" }),
            json!({ "problem": ["pears"] }),
            json!({}),
        ] {
            assert!(!sync(answer).unwrap_err().contains("pears"));
        }
        // To look at a problem is no failure.
        let source = json!({ "problem": "sync_failed" });
        assert!(check(&of(Action::Source), 200, &source).is_ok());
    }

    #[test]
    fn an_access_change_that_stops_the_app_fails() {
        let access = json!({ "state": "running", "pending": false, "problem": null });
        for operation in [set(), of(Action::Unset("API_KEY".to_owned()))] {
            assert!(check(&operation, 200, &access).is_ok());
            for (field, value) in [
                ("state", json!("failed")),
                ("state", Value::Null),
                ("pending", json!(true)),
                ("problem", json!("pears")),
            ] {
                let mut answer = access.clone();
                answer[field] = value;
                let problem = check(&operation, 200, &answer).unwrap_err();
                assert!(problem.contains("is kept"), "{problem}");
                assert!(!problem.contains("pears"), "{problem}");
            }
        }
    }
}
