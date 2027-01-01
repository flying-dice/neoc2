//! What an answer of the server means for the one who gave the command.
//!
//! The client has refused each answer that repeats the token or a submitted value.

mod shape;

use serde_json::Value;

use super::{Action, Operation};
use crate::TOKEN_VARIABLE;

const UNSURE: &str =
    "The change may have been made: look at what the server has before you send it again";
const UNEXPECTED: &str = "the server returned an unexpected result for this command";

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
    if !shape::is_result(operation, answer) {
        return Err(with_doubt(operation, UNEXPECTED));
    }
    // From here on, each field is there.
    match operation {
        Operation::App(_, Action::Sync | Action::Push(..)) => check_sync(answer)?,
        Operation::App(name, Action::Set { .. } | Action::Unset(_)) => {
            let is_applied = answer["state"] == "running"
                && answer["pending"] == false
                && answer["problem"].is_null();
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

/// After [`check`], for a promotion with this approval.
pub fn check_promotion(
    operation: &Operation,
    approval: &Value,
    answer: &Value,
) -> Result<(), String> {
    if shape::is_promotion_of(approval, answer) {
        Ok(())
    } else {
        Err(with_doubt(operation, UNEXPECTED))
    }
}

/// A sync succeeds for the server also if it has only noted what is wrong with the release.
fn check_sync(answer: &Value) -> Result<(), String> {
    if answer["problem"].is_null() {
        return Ok(());
    }
    let problem = match answer["problem"].as_str() {
        Some("sync_failed") => "the release could not be fetched",
        Some("bad_archive") => "the archive of the release is no app that the server can run",
        Some("tag_replaced") => "the tag of the release came before with another content",
        Some("did_not_start") => "the release did not start",
        _ => "the release has a problem that this version does not know",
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

/// Adds to the problem of a change that it may have been made.
pub(super) fn with_doubt(operation: &Operation, problem: &str) -> String {
    if operation.is_change() {
        format!("{problem}\n{UNSURE}")
    } else {
        problem.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::json;

    use super::*;
    use crate::{
        access::view,
        app::{Name, Version},
        feed::{Feed, Grants},
        github::{self, Release, Source},
        logs::{Event, Logs, Reason},
        policy::{Report, SettingKind},
    };

    fn of(action: Action) -> Operation {
        Operation::App(Name::new("shop").unwrap(), action)
    }

    fn set() -> Operation {
        of(Action::Set {
            field: "secrets",
            key: "API_KEY".to_owned(),
        })
    }

    fn unset() -> Operation {
        of(Action::Unset("API_KEY".to_owned()))
    }

    fn push() -> Operation {
        let query = "repository=a%2Fshop&asset=shop.tar.gz&tag=v0";
        of(Action::Push(query.to_owned(), "shop.tar.gz".into()))
    }

    fn set_source() -> Operation {
        of(Action::SetSource(json!({
            "repository": "a/shop", "asset": "shop.tar.gz",
            "automatic": false, "pinned": null, "resume": true,
        })))
    }

    fn app(version: u32) -> Value {
        json!({ "name": "shop", "path": "/apps/shop/", "state": "running", "version": version })
    }

    /// Of an app that runs, as the server makes it.
    fn access(settings: &[(&str, SettingKind)]) -> Value {
        let settings = settings.iter().map(|&(name, kind)| (name.to_owned(), kind));
        let mut access = view(&Report {
            requested: BTreeSet::new(),
            unmet: BTreeSet::new(),
            unused: BTreeSet::new(),
            settings: settings.collect(),
            is_pending: false,
        });
        access["name"] = json!("shop");
        access["version"] = json!(1);
        access["state"] = json!("running");
        access["problem"] = Value::Null;
        access
    }

    /// With `v1` as the candidate.
    fn candidate() -> Feed {
        let source = Source::new("a/shop", "shop.tar.gz").unwrap();
        let mut feed = Feed::new(source.clone(), false);
        let release = Release {
            tag: "v1".to_owned(),
            archive: b"v1".to_vec(),
        };
        let grants = Grants::new(["@neocloud/http"]).unwrap();
        feed.stage(&source, &release, grants).unwrap();
        feed
    }

    /// With `v1` live.
    fn promoted() -> Value {
        let mut feed = candidate();
        feed.promote("v1", &github::hash(b"v1")).unwrap();
        feed.activated("v1").unwrap();
        feed.summary()
    }

    /// Each operation but the removal, with the status and the answer of a success.
    fn results() -> Vec<(Operation, u16, Value)> {
        let mut status = app(1);
        status["problem"] = Value::Null;
        let time = "2026-12-29T04:47:06Z";
        let deployment =
            json!({ "version": 1, "live": true, "deployed_at": time, "live_at": time });
        let secret = || access(&[("API_KEY", SettingKind::Secret)]);
        let rollback = of(Action::RollBack(Version::new(3).unwrap()));
        vec![
            (Operation::List, 200, json!({ "apps": [app(1)] })),
            (of(Action::Status), 200, status),
            (of(Action::Deploy("shop".into())), 201, app(1)),
            (
                of(Action::History),
                200,
                json!({ "deployments": [deployment] }),
            ),
            (of(Action::Logs(None)), 200, json!({ "logs": [] })),
            (of(Action::Access), 200, secret()),
            (set(), 200, secret()),
            (unset(), 200, access(&[])),
            (rollback, 200, app(3)),
            (of(Action::Source), 200, promoted()),
            (set_source(), 200, promoted()),
            (of(Action::Sync), 200, promoted()),
            (push(), 200, promoted()),
            (of(Action::Promote), 200, promoted()),
        ]
    }

    #[test]
    fn a_success_is_one_line_of_json() {
        let list = check(&Operation::List, 200, &json!({ "apps": [] }));
        assert_eq!(list.as_deref(), Ok(r#"{"apps":[]}"#));
        let removed = check(&of(Action::Remove), 204, &Value::Null);
        assert_eq!(removed.as_deref(), Ok(r#"{"removed":true}"#));
        let deploy = of(Action::Deploy("shop".into()));
        let answer = app(1);
        assert_eq!(check(&deploy, 201, &answer), Ok(answer.to_string()));
        // Neither is the answer of this server.
        assert!(check(&deploy, 200, &answer).is_err());
        assert!(check(&Operation::List, 200, &Value::Null).is_err());
    }

    #[test]
    fn what_the_server_answers_is_a_success() {
        for (operation, status, answer) in results() {
            let line = check(&operation, status, &answer);
            assert_eq!(line, Ok(answer.to_string()), "{operation:?}");
            // As a newer server can have.
            let mut more = answer;
            more["more"] = json!(1);
            assert!(check(&operation, status, &more).is_ok(), "{operation:?}");
        }
        // An app that does not run, and why.
        let logs = Logs::default();
        let shop = Name::new("shop").unwrap();
        for version in [None, Some(Version::FIRST)] {
            let failure = Some(Reason::Script.into());
            logs.change(&shop, version, Event::DeploymentFailed, failure);
            let entry = logs.problem(&shop).unwrap().view();
            let mut status = app(1);
            status["state"] = json!("failed");
            status["problem"] = entry.clone();
            assert!(check(&of(Action::Status), 200, &status).is_ok());
            let entries = json!({ "logs": [entry] });
            assert!(check(&of(Action::Logs(Some(1))), 200, &entries).is_ok());
        }
        // A release that waits, also if it is not the one that was sent.
        let waiting = candidate().summary();
        assert!(waiting["candidate"].is_object());
        for operation in [of(Action::Source), of(Action::Sync), push(), set_source()] {
            let line = check(&operation, 200, &waiting);
            assert!(line.is_ok(), "{operation:?}: {line:?}");
        }
    }

    fn assert_no_result(operation: &Operation, status: u16, answer: &Value) {
        let problem = check(operation, status, answer).expect_err(&answer.to_string());
        assert!(problem.starts_with(UNEXPECTED), "{problem}");
        assert!(!problem.contains("pears"), "{problem}");
        let is_unsure = problem.contains(UNSURE);
        assert_eq!(is_unsure, operation.is_change(), "{operation:?}");
    }

    #[test]
    fn other_json_is_no_success() {
        for (operation, status, answer) in results() {
            for other in [
                json!({ "error": "pears" }),
                json!({}),
                json!(["pears"]),
                json!("pears"),
                Value::Null,
            ] {
                assert_no_result(&operation, status, &other);
            }
            for error in [json!("pears"), Value::Null] {
                let mut with_error = answer.clone();
                with_error["error"] = error;
                assert_no_result(&operation, status, &with_error);
            }
            for field in answer.as_object().unwrap().keys() {
                let mut without = answer.clone();
                without.as_object_mut().unwrap().remove(field);
                assert_no_result(&operation, status, &without);
                // No field is a list of numbers.
                let mut wrong = answer.clone();
                wrong[field] = json!([5521]);
                assert_no_result(&operation, status, &wrong);
            }
        }
    }

    #[test]
    fn a_part_of_an_answer_is_checked_too() {
        let mut list = json!({ "apps": [app(1)] });
        list["apps"][0]["path"] = json!("/apps/pears/");
        assert_no_result(&Operation::List, 200, &list);
        let history = json!({ "deployments": [{ "version": 1, "live": "pears" }] });
        assert_no_result(&of(Action::History), 200, &history);
        let logs = json!({ "logs": [{ "message": "pears" }] });
        assert_no_result(&of(Action::Logs(None)), 200, &logs);
        let mut status = app(1);
        status["problem"] = json!({ "error": "pears" });
        assert_no_result(&of(Action::Status), 200, &status);
        let mut source = candidate().summary();
        source["candidate"]["sha256"] = Value::Null;
        assert_no_result(&of(Action::Source), 200, &source);
    }

    #[test]
    fn a_result_is_about_what_was_asked_for() {
        let rollback = of(Action::RollBack(Version::new(3).unwrap()));
        let deploy = of(Action::Deploy("shop".into()));
        for (field, value) in [
            ("name", json!("pears")),
            ("path", json!("/apps/pears/")),
            ("state", json!("starting")),
            ("version", json!(0)),
            ("version", json!("3")),
        ] {
            let mut answer = app(3);
            answer[field] = value;
            assert_no_result(&rollback, 200, &answer);
            assert_no_result(&deploy, 201, &answer);
        }
        assert_no_result(&rollback, 200, &app(2));

        let mut other = access(&[("API_KEY", SettingKind::Secret)]);
        other["name"] = json!("pears");
        assert_no_result(&of(Action::Access), 200, &other);
        assert_no_result(&set(), 200, &other);
        // The change is not there.
        assert_no_result(&set(), 200, &access(&[]));
        let plain = access(&[("API_KEY", SettingKind::Plain)]);
        assert_no_result(&set(), 200, &plain);
        assert_no_result(&unset(), 200, &plain);

        for (field, value) in [
            ("repository", json!("a/pears")),
            ("asset", json!("pears.tar.gz")),
        ] {
            let mut answer = candidate().summary();
            answer[field] = value;
            assert_no_result(&push(), 200, &answer);
            assert_no_result(&set_source(), 200, &answer);
        }
        for (field, value) in [
            ("automatic", json!(true)),
            ("pinned", json!("pears")),
            // It was to be resumed.
            ("paused", json!(true)),
        ] {
            let mut answer = candidate().summary();
            answer[field] = value;
            assert_no_result(&set_source(), 200, &answer);
        }
        // It still waits.
        assert_no_result(&of(Action::Promote), 200, &candidate().summary());
        let mut failed = promoted();
        failed["problem"] = json!("did_not_start");
        assert_no_result(&of(Action::Promote), 200, &failed);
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
        let mut answer = promoted();
        for (problem, part) in [
            ("sync_failed", "could not be fetched"),
            ("bad_archive", "no app"),
            ("tag_replaced", "another content"),
            ("did_not_start", "did not start"),
            ("pears", "does not know"),
        ] {
            answer["problem"] = json!(problem);
            for operation in [of(Action::Sync), push()] {
                let failed = check(&operation, 200, &answer).unwrap_err();
                assert!(failed.contains(part), "{failed}");
                assert!(!failed.contains("pears"), "{failed}");
            }
            // To look at a problem is no failure.
            assert!(check(&of(Action::Source), 200, &answer).is_ok());
        }
    }

    #[test]
    fn an_access_change_that_stops_the_app_fails() {
        let with_secret = access(&[("API_KEY", SettingKind::Secret)]);
        for (operation, access) in [(set(), with_secret), (unset(), access(&[]))] {
            assert!(check(&operation, 200, &access).is_ok());
            for (field, value) in [
                ("state", json!("failed")),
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
