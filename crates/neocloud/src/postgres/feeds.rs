//! Keeps the feeds of apps, and which release a version was deployed from.
//!
//! What changes something needs a transaction from [`super::begin_change`], so that it counts together with the rest of that
//! change.

use std::error::Error;

use sqlx::PgConnection;

use crate::{
    app::{App, Name},
    feed::{Feed, Grants, Refusal, is_sha256},
    github::{Source, is_tag},
    policy::Capability,
};

/// For something that is kept, but is not what this server writes.
pub(super) fn unreadable(problem: impl Into<Box<dyn Error + Send + Sync>>) -> sqlx::Error {
    sqlx::Error::Decode(problem.into())
}

/// The feed of an app, with the archive of its candidate if there is one.
pub(super) async fn read_feed(
    connection: &mut PgConnection,
    name: &Name,
) -> sqlx::Result<Option<(Feed, Option<Vec<u8>>)>> {
    let select = "SELECT record, archive FROM neocloud.feeds WHERE app = $1";
    let feed: Option<(String, Option<Vec<u8>>)> = sqlx::query_as(select)
        .bind(name.to_string())
        .fetch_optional(connection)
        .await?;
    let Some((record, archive)) = feed else {
        return Ok(None);
    };
    let record = serde_json::from_str(&record).map_err(unreadable)?;
    let feed = Feed::from_json(&record, archive.as_deref()).map_err(unreadable)?;
    Ok(Some((feed, archive)))
}

/// `archive` is the one of the candidate, and takes the place of the one before. Without a candidate it has to be `None`.
pub(super) async fn write_feed(
    connection: &mut PgConnection,
    name: &Name,
    feed: &Feed,
    archive: Option<&[u8]>,
) -> sqlx::Result<()> {
    let upsert = "
        INSERT INTO neocloud.feeds (app, record, archive) VALUES ($1, $2, $3)
        ON CONFLICT (app) DO UPDATE SET record = excluded.record, archive = excluded.archive";
    sqlx::query(upsert)
        .bind(name.to_string())
        .bind(feed.to_json().to_string())
        .bind(archive)
        .execute(connection)
        .await?;
    Ok(())
}

/// For a version that an operator has made live, and not the feed. `app` is that version. Nothing happens without a feed.
/// Gives a [`Refusal`] if the release of that version has the tag of another content in the feed. The caller then has to undo the
/// whole change.
pub(super) async fn pause_feed(
    connection: &mut PgConnection,
    app: &App,
    version: i64,
) -> sqlx::Result<Result<(), Refusal>> {
    let Some((mut feed, archive)) = read_feed(connection, &app.name).await? else {
        return Ok(Ok(()));
    };
    let requested = Capability::requested_by(app);
    let grants = Grants::new(requested.iter().map(Capability::to_string)).map_err(unreadable)?;
    let release = read_release(connection, &app.name, version).await?;
    // The same tag means something else in another source.
    let release = release.filter(|release| release.source == *feed.wanted().0);
    let release = release
        .as_ref()
        .map(|release| (release.tag.as_str(), release.sha256.as_deref()));
    if let Err(refusal) = feed.rolled_back(release, grants) {
        return Ok(Err(refusal));
    }
    // The candidate goes if it is the release that is live now.
    let archive = archive.filter(|_| feed.candidate().is_some());
    write_feed(connection, &app.name, &feed, archive.as_deref()).await?;
    Ok(Ok(()))
}

/// `false` if there is none.
pub(super) async fn delete_feed(connection: &mut PgConnection, name: &str) -> sqlx::Result<bool> {
    let deleted = sqlx::query("DELETE FROM neocloud.feeds WHERE app = $1")
        .bind(name)
        .execute(connection)
        .await?;
    Ok(deleted.rows_affected() > 0)
}

/// Notes where a version comes from, which has to be there already. This goes with the version. `sha256` is of the archive.
pub(super) async fn write_release(
    connection: &mut PgConnection,
    name: &Name,
    version: i64,
    source: &Source,
    tag: &str,
    sha256: &str,
) -> sqlx::Result<()> {
    let insert = "
        INSERT INTO neocloud.version_releases (app, version, repository, asset, tag, sha256)
        VALUES ($1, $2, $3, $4, $5, $6)";
    sqlx::query(insert)
        .bind(name.to_string())
        .bind(version)
        .bind(source.repository())
        .bind(source.asset())
        .bind(tag)
        .bind(sha256)
        .execute(connection)
        .await?;
    Ok(())
}

/// What a version was deployed from.
struct KeptRelease {
    source: Source,
    tag: String,
    /// `None` for a version from before this was kept.
    sha256: Option<String>,
}

/// `None` if the version was not deployed from a release.
async fn read_release(
    connection: &mut PgConnection,
    name: &Name,
    version: i64,
) -> sqlx::Result<Option<KeptRelease>> {
    let select = "
        SELECT repository, asset, tag, sha256 FROM neocloud.version_releases
        WHERE app = $1 AND version = $2";
    let release: Option<(String, String, String, Option<String>)> = sqlx::query_as(select)
        .bind(name.to_string())
        .bind(version)
        .fetch_optional(connection)
        .await?;
    let Some((repository, asset, tag, sha256)) = release else {
        return Ok(None);
    };
    let source = Source::new(&repository, &asset).map_err(unreadable)?;
    // The feed takes both over, and could not be read again otherwise.
    let is_usable = sha256
        .as_deref()
        .is_none_or(|sha256| is_tag(&tag) && is_sha256(sha256));
    if !is_usable {
        return Err(unreadable(
            "the release of a version has a wrong tag or digest",
        ));
    }
    Ok(Some(KeptRelease {
        source,
        tag,
        sha256,
    }))
}
