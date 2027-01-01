//! Steps for an app that follows published releases. The archives are sent, so that nothing asks GitHub.

use std::{fs, thread};

use cucumber::{given, then, when};
use serde_json::{Value, json};

use crate::{
    World,
    client::Response,
    deploying::{archive_of, call, with_token},
};

const REPOSITORY: &str = "flying-dice/shop";

/// Into the folder with the name of the release. The app answers with that name.
#[given(regex = "^a release `([^`]+)` that asks for `([^`]+)`$")]
fn a_release(world: &mut World, tag: String, api: String) {
    let folder = world.dir.path().join(&tag);
    fs::create_dir_all(&folder).unwrap();
    let manifest = json!({ "apis": [api] }).to_string();
    fs::write(folder.join("neocloud.json"), manifest).unwrap();
    let script = format!(r#"require("@neocloud/http").on_request(function() return "{tag}" end)"#);
    fs::write(folder.join("main.luau"), script).unwrap();
}

fn sync_of(app: &str, repository: &str, tag: &str) -> String {
    format!("POST /api/apps/{app}/sync?repository={repository}&asset=shop.tar.gz&tag={tag}")
}

/// From [`REPOSITORY`] if the step names no other.
#[when(
    regex = "^I sync the folder `([^`]+)` as release `([^`]+)` of `([^`]+)`(?: from `([^`]+)`)?$"
)]
fn sync(world: &mut World, folder: String, tag: String, app: String, repository: String) {
    let repository = if repository.is_empty() {
        REPOSITORY
    } else {
        &repository
    };
    let archive = archive_of(world, &folder);
    world.send(&sync_of(&app, repository, &tag), &with_token(), &archive);
}

#[when(
    regex = "^I sync the folder `([^`]+)` as release `([^`]+)` of `([^`]+)` ([0-9]+) times at once$"
)]
fn sync_at_once(world: &mut World, folder: String, tag: String, app: String, times: usize) {
    let archive = archive_of(world, &folder);
    let sent = sync_of(&app, REPOSITORY, &tag);
    let address = world.server().address();
    let answers: Vec<Response> = thread::scope(|scope| {
        let syncs: Vec<_> = (0..times)
            .map(|_| scope.spawn(|| call(&address, &sent, &with_token(), &archive)))
            .collect();
        let answers = syncs.into_iter().map(|sync| sync.join().unwrap());
        answers.collect()
    });
    for answer in answers {
        assert_eq!(answer.status, 200, "{answer:?}");
    }
}

fn source_of(world: &World, app: &str) -> Value {
    let sent = format!("GET /api/apps/{app}/source");
    let response = call(&world.server().address(), &sent, &with_token(), b"");
    assert_eq!(response.status, 200, "{response:?}");
    serde_json::from_str(&response.body).unwrap()
}

/// The body of a promotion. Names what the source shows, as an operator does who has looked at it.
pub fn approval_of(world: &World, app: &str, tag: &str, grants: &str) -> Value {
    let source = source_of(world, app);
    let sha256 = source["candidate"]["sha256"].as_str();
    let sha256 = sha256.unwrap_or_else(|| panic!("nothing waits: {source}"));
    let grants: Vec<_> = grants.split(", ").collect();
    json!({
        "repository": source["repository"],
        "asset": source["asset"],
        "tag": tag,
        "sha256": sha256,
        "grant": grants,
    })
}

/// A step can name another repository and asset, with the digest that waits.
#[when(
    regex = "^I promote `([^`]+)` of `([^`]+)` with `([^`]+)`(?: from `([^`]+)` and `([^`]+)`)?$"
)]
fn promote(
    world: &mut World,
    tag: String,
    app: String,
    grants: String,
    repository: String,
    asset: String,
) {
    let mut body = approval_of(world, &app, &tag, &grants);
    if !repository.is_empty() {
        body["repository"] = repository.into();
        body["asset"] = asset.into();
    }
    let sent = format!("POST /api/apps/{app}/promote");
    world.send(&sent, &with_token(), body.to_string().as_bytes());
}

/// `actual` can have more fields, also in the objects in it.
fn assert_has(actual: &Value, expected: &Value) {
    let Some(fields) = expected.as_object() else {
        assert_eq!(actual, expected);
        return;
    };
    for (name, expected) in fields {
        let field = actual.get(name);
        let field = field.unwrap_or_else(|| panic!("there is no `{name}` in {actual}"));
        assert_has(field, expected);
    }
}

#[then(regex = "^the source of `([^`]+)` has `(.+)`$")]
fn source_has(world: &mut World, app: String, expected: String) {
    let expected = serde_json::from_str(&expected).unwrap();
    assert_has(&source_of(world, &app), &expected);
}

/// Also checks that the preview names the content that waits, which is what a promotion has to name.
#[then(regex = "^the preview of `([^`]+)` has `(.+)`$")]
fn preview_has(world: &mut World, app: String, expected: String) {
    let response = world.last_response.as_ref().unwrap();
    assert_eq!(response.status, 200, "{response:?}");
    let preview: Value = serde_json::from_str(&response.body).unwrap();
    assert_has(&preview, &serde_json::from_str(&expected).unwrap());
    let source = source_of(world, &app);
    assert!(preview["sha256"].is_string(), "{preview}");
    assert_eq!(preview["sha256"], source["candidate"]["sha256"]);
}

#[then("the API refuses it")]
fn refuses(world: &mut World) {
    let response = world.last_response.as_ref().unwrap();
    assert!((400..500).contains(&response.status), "{response:?}");
    let body: Value = serde_json::from_str(&response.body).unwrap();
    assert!(body["error"].is_string(), "{response:?}");
}
