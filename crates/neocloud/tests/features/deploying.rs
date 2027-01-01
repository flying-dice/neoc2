//! Steps for a server with a database.

use std::process::Command;

use cucumber::{given, then, when};
use flate2::{Compression, write::GzEncoder};
use serde_json::Value;
use sqlx::{Connection, PgConnection};

use crate::{
    Server, World, a_postgresql,
    client::{Response, request},
};

/// Only for these tests. No answer has it for another reason, unlike a word such as `secret`, which is a kind of setting.
pub const TOKEN: &str = "fixture-api-token-for-neocloud-feature-tests-only";
/// The same after a restart, or the server could not read what it has kept.
const SECRET_KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

impl World {
    fn serve(&mut self) {
        // The one before has to end first.
        self.server = None;
        self.server = Some(Server::run(self.serve_command()));
        self.server().address();
    }

    fn serve_command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_neocloud"));
        command
            .arg("serve")
            .env("NEOCLOUD_DATABASE_URL", &self.database_url)
            .env("NEOCLOUD_API_TOKEN", TOKEN)
            .env("NEOCLOUD_SECRET_KEY", SECRET_KEY);
        command
    }

    /// `sent` is a method and a path.
    pub fn send(&mut self, sent: &str, header: &str, body: &[u8]) {
        let response = call(&self.server().address(), sent, header, body);
        self.last_response = Some(response);
    }
}

/// `sent` is a method and a path.
pub fn call(address: &str, sent: &str, header: &str, body: &[u8]) -> Response {
    let (method, path) = sent.split_once(' ').unwrap();
    let head = format!("{header}\r\nContent-Length: {}\r\n", body.len());
    request(address, method, path, &head, body)
}

pub fn with_token() -> String {
    format!("Authorization: Bearer {TOKEN}")
}

#[given("a server with a database")]
fn a_server(world: &mut World) {
    a_postgresql(world);
    world.serve();
}

#[when("the server starts again")]
fn starts_again(world: &mut World) {
    world.serve();
}

#[when("I try to start the server")]
#[when("I try to start the server again")]
fn tries_to_start_again(world: &mut World) {
    // The one before has to end first.
    world.server = None;
    world.server = Some(Server::run(world.serve_command()));
}

#[given(regex = "^I deploy the folder `(.+)` as `(.+)`$")]
#[when(regex = "^I deploy the folder `(.+)` as `(.+)`$")]
fn deploy(world: &mut World, folder: String, name: String) {
    let archive = archive_of(world, &folder);
    let path = format!("POST /api/apps/{name}/deployments");
    world.change(&path, &archive);
}

#[given(regex = "^I have seen the revision of `(.+)`$")]
fn has_seen_revision(world: &mut World, name: String) {
    let header = format!("{}\r\nX-NeoCloud-Revisions: 1", with_token());
    let response = call(&world.server().address(), "GET /api/apps", &header, b"");
    assert_eq!(response.status, 200, "{response:?}");
    let body: Value = serde_json::from_str(&response.body).unwrap();
    let mut apps = body["apps"].as_array().unwrap().iter();
    let app = apps.find(|app| app["name"] == name.as_str()).unwrap();
    world.seen_revision = app["revision"].as_str().unwrap().to_owned();
}

#[when(regex = "^I replace that revision of `(.+)` with the folder `(.+)`$")]
fn replace(world: &mut World, name: String, folder: String) {
    let archive = archive_of(world, &folder);
    let revision = &world.seen_revision;
    let header = format!("{}\r\nX-NeoCloud-Revision: {revision}", with_token());
    world.send(&format!("POST /api/apps/{name}/replace"), &header, &archive);
}

/// The `.tar.gz` of a folder.
pub fn archive_of(world: &World, folder: &str) -> Vec<u8> {
    let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    archive
        .append_dir_all(".", world.dir.path().join(folder))
        .unwrap();
    archive.into_inner().unwrap().finish().unwrap()
}

pub async fn connect(world: &World) -> PgConnection {
    let url = world.database_url.clone();
    // On a thread of its own: steps of other scenarios block this one, for longer than PostgreSQL waits for a login.
    let login = tokio::spawn(async move { PgConnection::connect(&url).await.unwrap() });
    login.await.unwrap()
}

#[given("something else has locked the database")]
async fn is_locked(world: &mut World) {
    let mut connection = connect(world).await;
    // Others can still read it.
    let lock = "BEGIN; LOCK TABLE neocloud.versions IN SHARE MODE";
    sqlx::raw_sql(lock).execute(&mut connection).await.unwrap();
    // Until the scenario ends.
    world.holds_lock = Some(connection);
}

#[given(regex = "^the database has an app `(.+)` with the script `(.+)`$")]
async fn has_app(world: &mut World, name: String, script: String) {
    let mut connection = connect(world).await;
    sqlx::query("INSERT INTO neocloud.versions (app, number, live_order) VALUES ($1, 1, 1)")
        .bind(&name)
        .execute(&mut connection)
        .await
        .unwrap();
    sqlx::query("INSERT INTO neocloud.version_files VALUES ($1, 1, 'main.luau', $2)")
        .bind(name)
        .bind(script.into_bytes())
        .execute(&mut connection)
        .await
        .unwrap();
}

#[when(regex = "^I send `([A-Z]+ [^ ]+)`$")]
fn send(world: &mut World, sent: String) {
    world.send(&sent, &with_token(), b"");
}

#[when(regex = "^I send `(.+)` with the header `(.+)`$")]
fn send_with_header(world: &mut World, sent: String, header: String) {
    world.send(&sent, &header, b"");
}

#[when(regex = "^I start the server without `(.+)`$")]
fn start_without(world: &mut World, variable: String) {
    let mut command = world.serve_command();
    command.env_remove(variable);
    world.server = Some(Server::run(command));
}

#[then(regex = "^the API answers ([0-9]+) with `(.*)`$")]
fn api_answers(world: &mut World, status: u16, body: String) {
    let response = world.last_response.as_ref().unwrap();
    assert_eq!((response.status, &response.body), (status, &body));
}
