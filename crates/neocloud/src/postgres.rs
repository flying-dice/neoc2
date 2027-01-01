//! Keeps deployed apps, their policies and their feeds in PostgreSQL.

mod feeds;

use std::{collections::BTreeMap, error::Error, time::Duration};

use sqlx::{Connection, PgConnection, Transaction, postgres::PgConnectOptions};
use tokio::time::timeout;

use self::feeds::{
    delete_feed, pause_feed, read_feed, read_release, unreadable, write_feed, write_release,
};
use crate::{
    app::{App, AppFiles, Name, Version},
    deployments::{KeptRelease, KeptVersion, NotStored, Store},
    feed::Feed,
    github::Source,
    policy::Policy,
};

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// For each step of a change, whatever holds it up: a lock in the database, or a connection on which nothing comes any more.
const LONGEST_STEP: Duration = Duration::from_secs(10);
/// Whoever asks whether the server is well does not wait for long.
const LONGEST_CHECK: Duration = Duration::from_secs(3);

/// The lock in PostgreSQL that each change holds until its end. Any number does that nothing else in the database uses.
pub(crate) const CHANGES: i64 = 0x6e65_6f63_6c6f_7564;

/// Of each app, counted by when they were last live.
const VERSIONS_KEPT: i64 = 20;

/// A schema of its own, because the database can have tables of others. The live version of an app is the one with the highest `live_order`: an order and no
/// time, because clocks go back.
///
/// A database from before there were versions has `app_files`, whose apps become version 1. It is changed in place, because a copy of all files could take
/// longer than a step may. The view takes the name of that table, so that a server from then fails when it starts. It would find no apps otherwise, and
/// keep new ones where this server does not look. If there are such apps all the same, only the operator knows which ones count, so this server does not start.
///
/// `written` is the [`Policy::stamp`]. It is from a sequence, so that it does not come again after an app was removed.
///
/// `sha256` is of the archive of a release. It is null for versions from before it was kept.
const TABLES: &str = "
    CREATE SCHEMA IF NOT EXISTS neocloud;
    CREATE TABLE IF NOT EXISTS neocloud.versions (
        app text NOT NULL,
        number bigint NOT NULL,
        live_order bigint NOT NULL,
        deployed_at timestamptz NOT NULL DEFAULT now(),
        live_at timestamptz NOT NULL DEFAULT now(),
        PRIMARY KEY (app, number)
    );
    DO $$
    BEGIN
        IF NOT EXISTS (SELECT FROM pg_tables WHERE schemaname = 'neocloud' AND tablename = 'app_files') THEN
            RETURN;
        END IF;
        IF to_regclass('neocloud.version_files') IS NULL THEN
            ALTER TABLE neocloud.app_files RENAME TO version_files;
            ALTER TABLE neocloud.version_files ADD COLUMN version bigint NOT NULL DEFAULT 1;
            ALTER TABLE neocloud.version_files
                ALTER COLUMN version DROP DEFAULT,
                DROP CONSTRAINT app_files_pkey,
                ADD PRIMARY KEY (app, version, path);
            INSERT INTO neocloud.versions (app, number, live_order) SELECT DISTINCT app, 1, 1 FROM neocloud.version_files;
            ALTER TABLE neocloud.version_files
                ADD FOREIGN KEY (app, version) REFERENCES neocloud.versions ON DELETE CASCADE;
        ELSIF EXISTS (SELECT FROM neocloud.app_files) THEN
            RAISE EXCEPTION 'an older server has kept apps in neocloud.app_files, beside the versions of this one. Nothing has changed. To start with the versions, run `ALTER TABLE neocloud.app_files RENAME TO older_app_files`, and then deploy again what you need from there';
        ELSE
            DROP TABLE neocloud.app_files;
        END IF;
    END $$;
    CREATE TABLE IF NOT EXISTS neocloud.version_files (
        app text NOT NULL,
        version bigint NOT NULL,
        path text NOT NULL,
        content bytea NOT NULL,
        PRIMARY KEY (app, version, path),
        FOREIGN KEY (app, version) REFERENCES neocloud.versions ON DELETE CASCADE
    );
    CREATE TABLE IF NOT EXISTS neocloud.policies (
        app text PRIMARY KEY,
        record text NOT NULL
    );
    CREATE SEQUENCE IF NOT EXISTS neocloud.policy_writes;
    ALTER TABLE neocloud.policies
        ADD COLUMN IF NOT EXISTS written bigint NOT NULL DEFAULT nextval('neocloud.policy_writes');
    CREATE TABLE IF NOT EXISTS neocloud.version_releases (
        app text NOT NULL,
        version bigint NOT NULL,
        repository text NOT NULL,
        asset text NOT NULL,
        tag text NOT NULL,
        PRIMARY KEY (app, version),
        FOREIGN KEY (app, version) REFERENCES neocloud.versions ON DELETE CASCADE
    );
    ALTER TABLE neocloud.version_releases ADD COLUMN IF NOT EXISTS sha256 text;
    CREATE TABLE IF NOT EXISTS neocloud.feeds (
        app text PRIMARY KEY,
        record text NOT NULL,
        archive bytea
    );
    CREATE OR REPLACE VIEW neocloud.app_files AS SELECT 'this database needs a newer NeoCloud' AS problem";

/// Each use makes a connection of its own. There are few, and none is left that something has gone wrong with.
pub struct Postgres(PgConnectOptions);

impl Postgres {
    /// Makes its tables if they are not there.
    pub async fn new(database: PgConnectOptions) -> Outcome<Self> {
        // PostgreSQL then gives up too, and does not go on with something that nobody waits for.
        let limit = LONGEST_STEP.as_millis().to_string();
        let postgres = Self(database.options([
            ("statement_timeout", limit.clone()),
            // Of a connection that was lost. It would hold the lock of all changes.
            ("idle_in_transaction_session_timeout", limit),
        ]));
        let mut connection = postgres.connect().await?;
        in_time(async {
            let mut transaction = begin_change(&mut connection).await?;
            sqlx::raw_sql(TABLES).execute(&mut *transaction).await?;
            transaction.commit().await
        })
        .await?;
        Ok(postgres)
    }

    async fn connect(&self) -> Outcome<PgConnection> {
        in_time(PgConnection::connect_with(&self.0)).await
    }

    /// For a change, which has to start with [`begin_change`].
    async fn connect_to_change(&self) -> Result<PgConnection, NotStored> {
        self.connect().await.map_err(NotStored::Failed)
    }
}

/// A transaction that no other change runs beside.
async fn begin_change(
    connection: &mut PgConnection,
) -> sqlx::Result<Transaction<'_, sqlx::Postgres>> {
    let mut transaction = connection.begin().await?;
    // Whatever the default of the database is: with a stricter level, all statements would see what was there before the wait.
    sqlx::raw_sql("SET TRANSACTION ISOLATION LEVEL READ COMMITTED")
        .execute(&mut *transaction)
        .await?;
    // A change that did not answer in time can still go on in PostgreSQL. This waits for its end, so that the next statement sees what it did.
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(CHANGES)
        .execute(&mut *transaction)
        .await?;
    Ok(transaction)
}

/// Replaces the one that `policy` comes from, and gives the new [`Policy::stamp`]. `None` if that one is not there any more, and then this writes nothing. An
/// app without versions gets no policy, because a later app with its name would have it. `transaction` is one of [`begin_change`].
async fn write_policy(
    transaction: &mut PgConnection,
    name: &str,
    policy: &Policy,
) -> sqlx::Result<Option<i64>> {
    let record = policy.to_record();
    let write = match policy.stamp() {
        Some(stamp) => sqlx::query_scalar(
            "UPDATE neocloud.policies SET record = $2, written = nextval('neocloud.policy_writes')
            WHERE app = $1 AND written = $3 RETURNING written",
        )
        .bind(name)
        .bind(record)
        .bind(stamp),
        None => sqlx::query_scalar(
            "INSERT INTO neocloud.policies (app, record)
            SELECT $1, $2 WHERE EXISTS (SELECT FROM neocloud.versions WHERE app = $1)
            ON CONFLICT (app) DO NOTHING RETURNING written",
        )
        .bind(name)
        .bind(record),
    };
    write.fetch_optional(transaction).await
}

/// For a decision that was made with a policy that is not the current one.
fn outdated(name: &Name) -> NotStored {
    NotStored::Failed(format!("the policy of `{name}` has changed since it was read").into())
}

/// `None` if there is no such version.
async fn read_files(
    connection: &mut PgConnection,
    name: &Name,
    version: Version,
) -> sqlx::Result<Option<AppFiles>> {
    let select = "SELECT path, content FROM neocloud.version_files WHERE app = $1 AND version = $2";
    let files: Vec<(String, Vec<u8>)> = sqlx::query_as(select)
        .bind(name.to_string())
        .bind(i64::from(version.number()))
        .fetch_all(connection)
        .await?;
    // An app that is kept has the file that runs first at least.
    Ok((!files.is_empty()).then(|| AppFiles::from(BTreeMap::from_iter(files))))
}

/// PostgreSQL undoes what has no `COMMIT`, so only a failure from here on can leave the change made.
async fn commit(transaction: Transaction<'_, sqlx::Postgres>) -> Result<(), NotStored> {
    in_time(transaction.commit())
        .await
        .map_err(NotStored::Unsure)
}

async fn in_time<T>(step: impl Future<Output = sqlx::Result<T>>) -> Outcome<T> {
    let done = timeout(LONGEST_STEP, step).await;
    Ok(done.map_err(|_| "PostgreSQL does not answer")??)
}

/// Fails for a number that this has not written.
fn version_of(number: i64) -> Outcome<Version> {
    let version = u32::try_from(number).ok().and_then(Version::new);
    Ok(version.ok_or_else(|| format!("{number} is no version"))?)
}

impl Store for Postgres {
    async fn check(&self) -> Outcome<()> {
        let check = async {
            let mut connection = self.connect().await?;
            in_time(sqlx::raw_sql("SELECT 1").execute(&mut connection)).await?;
            Outcome::Ok(())
        };
        let checked = timeout(LONGEST_CHECK, check).await;
        checked.map_err(|_| "PostgreSQL does not answer")?
    }

    async fn save(
        &self,
        app: &App,
        policy: &Policy,
        release: Option<(&Feed, &Source, &str)>,
    ) -> Result<Version, NotStored> {
        let name = app.name.to_string();
        let (paths, contents): (Vec<_>, Vec<_>) = app.files.iter().unzip();
        let mut connection = self.connect_to_change().await?;
        let change = async {
            let mut transaction = begin_change(&mut connection).await?;
            let insert = "
                INSERT INTO neocloud.versions (app, number, live_order)
                SELECT $1, coalesce(max(number), 0) + 1, coalesce(max(live_order), 0) + 1 FROM neocloud.versions WHERE app = $1
                RETURNING number";
            let number: i64 = sqlx::query_scalar(insert)
                .bind(&name)
                .fetch_one(&mut *transaction)
                .await?;
            let insert = "
                INSERT INTO neocloud.version_files (app, version, path, content)
                SELECT $1, $2, * FROM unnest($3::text[], $4::bytea[])";
            sqlx::query(insert)
                .bind(&name)
                .bind(number)
                .bind(paths)
                .bind(contents)
                .execute(&mut *transaction)
                .await?;
            // Their files go with them.
            let delete = "
                DELETE FROM neocloud.versions WHERE app = $1 AND number NOT IN
                (SELECT number FROM neocloud.versions WHERE app = $1 ORDER BY live_order DESC LIMIT $2)";
            sqlx::query(delete)
                .bind(&name)
                .bind(VERSIONS_KEPT)
                .execute(&mut *transaction)
                .await?;
            let written = write_policy(&mut transaction, &name, policy).await?;
            if written.is_none() {
                return Ok(None);
            }
            if let Some((feed, source, tag)) = release {
                let sha256 = feed
                    .digest(tag)
                    .ok_or_else(|| unreadable(format!("the feed has no release `{tag}`")))?;
                write_release(&mut transaction, &app.name, number, source, tag, sha256).await?;
                // The candidate is live now, so that none is left.
                write_feed(&mut transaction, &app.name, feed, None).await?;
            } else {
                // A new version is from no release yet, so that the feed has nothing to refuse.
                let paused = pause_feed(&mut transaction, app, number).await?;
                paused.map_err(unreadable)?;
            }
            Ok(Some((transaction, number)))
        };
        let changed = in_time(change).await.map_err(NotStored::Failed)?;
        let (transaction, number) = changed.ok_or_else(|| outdated(&app.name))?;
        let version = version_of(number).map_err(NotStored::Failed)?;
        commit(transaction).await?;
        Ok(version)
    }

    async fn make_live(
        &self,
        app: &App,
        version: Version,
        policy: &Policy,
    ) -> Result<(), NotStored> {
        let number = i64::from(version.number());
        let mut connection = self.connect_to_change().await?;
        let change = async {
            let mut transaction = begin_change(&mut connection).await?;
            let select = "SELECT written FROM neocloud.policies WHERE app = $1";
            let current: Option<i64> = sqlx::query_scalar(select)
                .bind(app.name.to_string())
                .fetch_optional(&mut *transaction)
                .await?;
            if current != policy.stamp() {
                return Ok(None);
            }
            let update = "
                UPDATE neocloud.versions SET live_at = now(),
                    live_order = (SELECT max(live_order) + 1 FROM neocloud.versions WHERE app = $1)
                WHERE app = $1 AND number = $2";
            let updated = sqlx::query(update)
                .bind(app.name.to_string())
                .bind(number)
                .execute(&mut *transaction)
                .await?;
            let paused = pause_feed(&mut transaction, app, number).await?;
            // After a refusal, the transaction ends here without a `COMMIT`.
            let changed = paused.map(|()| (transaction, updated.rows_affected()));
            Ok(Some(changed))
        };
        let changed = in_time(change).await.map_err(NotStored::Failed)?;
        let changed = changed.ok_or_else(|| outdated(&app.name))?;
        let (transaction, updated) =
            changed.map_err(|refusal| NotStored::Failed(refusal.into()))?;
        if updated == 0 {
            let problem = format!("version {version} of `{}` is not there", app.name);
            return Err(NotStored::Failed(problem.into()));
        }
        commit(transaction).await
    }

    async fn live(&self) -> Outcome<Vec<(Name, Version)>> {
        let mut connection = self.connect().await?;
        let live = sqlx::query_as(
            "SELECT DISTINCT ON (app) app, number FROM neocloud.versions ORDER BY app, live_order DESC",
        );
        let live: Vec<(String, i64)> = in_time(live.fetch_all(&mut connection)).await?;
        let live = live.into_iter();
        live.map(|(name, number)| Ok((Name::new(&name)?, version_of(number)?)))
            .collect()
    }

    async fn load(&self, name: &Name, version: Version) -> Outcome<Option<App>> {
        let mut connection = self.connect().await?;
        let files = in_time(read_files(&mut connection, name, version)).await?;
        // Its manifest is one of them, so the app gets the same as when it was deployed.
        let app = files.map(|files| App::new(name.clone(), files));
        Ok(app.transpose()?)
    }

    async fn versions(&self, name: &Name) -> Outcome<Vec<KeptVersion>> {
        let mut connection = self.connect().await?;
        let versions = sqlx::query_as(
            r#"SELECT number,
                to_char(deployed_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"'),
                to_char(live_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"')
            FROM neocloud.versions WHERE app = $1 ORDER BY number DESC"#,
        )
        .bind(name.to_string());
        let versions: Vec<(i64, String, String)> =
            in_time(versions.fetch_all(&mut connection)).await?;
        let versions = versions.into_iter();
        versions
            .map(|(number, deployed_at, live_at)| {
                Ok(KeptVersion {
                    version: version_of(number)?,
                    deployed_at,
                    live_at,
                })
            })
            .collect()
    }

    async fn version_release(&self, name: &Name, version: Version) -> Outcome<Option<KeptRelease>> {
        let mut connection = self.connect().await?;
        // As for the policy: a change that did not answer in time can have made this version.
        let read = async {
            let mut transaction = begin_change(&mut connection).await?;
            let number = i64::from(version.number());
            let release = read_release(&mut transaction, name, number).await?;
            transaction.commit().await?;
            Ok(release)
        };
        in_time(read).await
    }

    async fn policy(&self, name: &Name) -> Outcome<Option<Policy>> {
        let mut connection = self.connect().await?;
        // Not a change, but it has to wait for the end of one that did not answer in time.
        let read = async {
            let mut transaction = begin_change(&mut connection).await?;
            let select = "SELECT record, written FROM neocloud.policies WHERE app = $1";
            let kept: Option<(String, i64)> = sqlx::query_as(select)
                .bind(name.to_string())
                .fetch_optional(&mut *transaction)
                .await?;
            transaction.commit().await?;
            Ok(kept)
        };
        let Some((record, stamp)) = in_time(read).await? else {
            return Ok(None);
        };
        let mut policy = Policy::from_record(name.clone(), &record)?;
        policy.set_stamp(stamp);
        Ok(Some(policy))
    }

    async fn put_policy(&self, name: &Name, policy: &mut Policy) -> Result<(), NotStored> {
        let mut connection = self.connect_to_change().await?;
        let change = async {
            let mut transaction = begin_change(&mut connection).await?;
            let written = write_policy(&mut transaction, &name.to_string(), policy).await?;
            Ok(written.map(|stamp| (transaction, stamp)))
        };
        let changed = in_time(change).await.map_err(NotStored::Failed)?;
        let (transaction, stamp) = changed.ok_or_else(|| outdated(name))?;
        commit(transaction).await?;
        policy.set_stamp(stamp);
        Ok(())
    }

    async fn feed(&self, name: &Name) -> Outcome<Option<(Feed, Option<Vec<u8>>)>> {
        let mut connection = self.connect().await?;
        // As for the policy: a change that did not answer in time can have another feed.
        let read = async {
            let mut transaction = begin_change(&mut connection).await?;
            let kept = read_feed(&mut transaction, name).await?;
            transaction.commit().await?;
            Ok(kept)
        };
        in_time(read).await
    }

    async fn put_feed(
        &self,
        name: &Name,
        feed: &Feed,
        archive: Option<&[u8]>,
    ) -> Result<(), NotStored> {
        let mut connection = self.connect_to_change().await?;
        let change = async {
            let mut transaction = begin_change(&mut connection).await?;
            write_feed(&mut transaction, name, feed, archive).await?;
            Ok(transaction)
        };
        let transaction = in_time(change).await.map_err(NotStored::Failed)?;
        commit(transaction).await
    }

    async fn remove(&self, name: &Name) -> Result<bool, NotStored> {
        let name = name.to_string();
        let mut connection = self.connect_to_change().await?;
        let change = async {
            let mut transaction = begin_change(&mut connection).await?;
            // Their files go with them.
            sqlx::query("DELETE FROM neocloud.versions WHERE app = $1")
                .bind(&name)
                .execute(&mut *transaction)
                .await?;
            // An app that gets this name later must not get its grants and settings.
            sqlx::query("DELETE FROM neocloud.policies WHERE app = $1")
                .bind(&name)
                .execute(&mut *transaction)
                .await?;
            // An app can have a feed before its first version.
            let had_feed = delete_feed(&mut transaction, &name).await?;
            Ok((transaction, had_feed))
        };
        let (transaction, had_feed) = in_time(change).await.map_err(NotStored::Failed)?;
        commit(transaction).await?;
        Ok(had_feed)
    }
}
