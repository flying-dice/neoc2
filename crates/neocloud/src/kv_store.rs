//! What apps keep by key: values of their own, and the registry in which they show up on the desktop.
//!
//! The caller is always the [`Name`] that the host has for an app, and never one that a script gives. Whether an app's own manifest lets it use any of
//! this is checked before, where its modules are. Only what the owner of the registry shares is checked here, each time.

use std::{
    collections::BTreeMap,
    error::Error,
    fmt::{self, Display, Formatter},
    io::{self, Write},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use serde_json::Value;
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use tokio::{
    sync::Mutex as Turn,
    time::{Instant, timeout, timeout_at},
};

use crate::{app::Name, manifest::FILE as MANIFEST};

/// The app that has the registry, `kv://apps/registry`.
pub const REGISTRY_OWNER: &str = "apps";
/// A larger one shares nothing.
const LARGEST_MANIFEST: i32 = 1 << 20;

const LONGEST_KEY: usize = 512;
/// As JSON. Chats keeps pictures of 200 kB.
const LARGEST_VALUE: usize = 256 << 10;
const LARGEST_REGISTRY_ENTRY: usize = 8 << 10;
/// `serde_json` does not read back what is deeper than 127.
const DEEPEST_VALUE: usize = 100;
/// Of one app.
const MOST_ENTRIES: usize = 1000;
/// Of one app, with the keys.
const MOST_BYTES: usize = 32 << 20;
const MOST_LISTED: usize = 1000;

/// For a whole operation, with the wait for the ones before it.
pub const LONGEST_OPERATION: Duration = Duration::from_secs(5);
/// For all apps. Each has one at most, so that none takes them all.
const MOST_CONNECTIONS: u32 = 8;

/// Beside the deployed apps, in a database that no app has a login for. The values are `text`, since `jsonb` cannot have a `\u0000`.
const TABLES: &str = "
    CREATE TABLE IF NOT EXISTS neocloud.kv_entries (
        app text NOT NULL,
        key text NOT NULL,
        value text NOT NULL,
        PRIMARY KEY (app, key)
    );
    CREATE TABLE IF NOT EXISTS neocloud.registry_entries (
        publisher text PRIMARY KEY,
        value text NOT NULL
    )";

/// Its text is for scripts, so it says nothing about the database.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KvError {
    Key,
    TooDeep,
    /// With the most bytes that it could have.
    TooLarge(usize),
    Full,
    /// An app may only publish under its own name.
    NotOwnKey,
    /// Also if there is no owner.
    NotShared,
    /// The manifest of the app does not ask for it.
    NotGranted,
    /// Another version of the app is live.
    Replaced,
    /// The app does too much at once.
    Busy,
    /// A change can have been made all the same.
    Unavailable,
}

impl Display for KvError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Key => write!(
                formatter,
                "a key takes 1 to {LONGEST_KEY} bytes, and none of them is zero"
            ),
            Self::TooDeep => write!(
                formatter,
                "a value may have {DEEPEST_VALUE} arrays and objects inside each other"
            ),
            Self::TooLarge(most) => {
                write!(formatter, "a value may have {most} bytes as JSON here")
            }
            Self::Full => write!(
                formatter,
                "an app may keep {MOST_ENTRIES} values and {} MiB of them",
                MOST_BYTES >> 20
            ),
            Self::NotOwnKey => {
                formatter.write_str("an app can only publish under its own name in the registry")
            }
            Self::NotShared => write!(
                formatter,
                "`kv://{REGISTRY_OWNER}/registry` is not shared with this app"
            ),
            Self::NotGranted => {
                write!(formatter, "the app has to ask for this in its `{MANIFEST}`")
            }
            Self::Replaced => formatter.write_str("another version of the app is live"),
            Self::Busy => {
                formatter.write_str("the app uses the key-value store too often at the same time")
            }
            Self::Unavailable => formatter.write_str(
                "the key-value store does not answer now, and a change may or may not be made",
            ),
        }
    }
}

impl Error for KvError {}

pub struct KvStore {
    backend: Backend,
    /// An app has one operation at a time. So it does not get past its limits with several at once either.
    turns: Mutex<BTreeMap<Name, Arc<Turn<()>>>>,
}

enum Backend {
    Memory(Mutex<Memory>),
    Postgres(PgPool),
}

#[derive(Default)]
struct Memory {
    private: BTreeMap<Name, BTreeMap<String, String>>,
    registry: BTreeMap<String, String>,
    /// With any app. Otherwise only the owner has the registry, since no other app is deployed.
    shares_registry: bool,
}

impl Memory {
    fn may_use_registry(&self, app: &Name) -> bool {
        self.shares_registry || owns_registry(app)
    }
}

impl KvStore {
    /// For `dev`. Ends with the server.
    pub fn in_memory() -> Self {
        Self::new(Backend::Memory(Mutex::default()))
    }

    /// For the test of one version, which alone uses it. Its registry is shared, whatever the real owner shares, and has only what that version puts there.
    pub fn for_one_test() -> Self {
        Self::new(Backend::Memory(Mutex::new(Memory {
            shares_registry: true,
            ..Memory::default()
        })))
    }

    /// For `serve`, with the administrator's login. [`crate::postgres::Postgres::new`] has to come before, because it makes the schema and the versions.
    pub async fn postgres(database: PgConnectOptions) -> sqlx::Result<Self> {
        // PostgreSQL then gives up too.
        let limit = LONGEST_OPERATION.as_millis().to_string();
        let database = database.options([
            ("statement_timeout", limit.clone()),
            ("idle_in_transaction_session_timeout", limit),
        ]);
        let pool = PgPoolOptions::new()
            .max_connections(MOST_CONNECTIONS)
            .acquire_timeout(LONGEST_OPERATION)
            .connect_with(database)
            .await?;
        sqlx::raw_sql(TABLES).execute(&pool).await?;
        Ok(Self::new(Backend::Postgres(pool)))
    }

    fn new(backend: Backend) -> Self {
        Self {
            backend,
            turns: Mutex::default(),
        }
    }

    /// `None` if there is nothing. A `null` that was put there is a value.
    pub async fn get(&self, app: &Name, key: &str) -> Result<Option<Value>, KvError> {
        check_key(key)?;
        let value = self.in_turn(app, async {
            match &self.backend {
                Backend::Memory(memory) => {
                    let memory = lock(memory);
                    let value = memory.private.get(app).and_then(|own| own.get(key));
                    Ok(value.cloned())
                }
                Backend::Postgres(pool) => {
                    sqlx::query_scalar(
                        "SELECT value FROM neocloud.kv_entries WHERE app = $1 AND key = $2",
                    )
                    .bind(app.to_string())
                    .bind(key)
                    .fetch_optional(pool)
                    .await
                }
            }
        });
        value.await?.as_deref().map(decode).transpose()
    }

    /// In place of an earlier value.
    pub async fn put(&self, app: &Name, key: &str, value: &Value) -> Result<(), KvError> {
        check_key(key)?;
        let value = encode(value, LARGEST_VALUE)?;
        let has_room = self.in_turn(app, async {
            match &self.backend {
                Backend::Memory(memory) => {
                    let mut memory = lock(memory);
                    let own = memory.private.entry(app.clone()).or_default();
                    Ok(put_in_memory(own, key, value))
                }
                Backend::Postgres(pool) => put_in_postgres(pool, app, key, &value).await,
            }
        });
        has_room.await?.then_some(()).ok_or(KvError::Full)
    }

    /// Whether it was there.
    pub async fn delete(&self, app: &Name, key: &str) -> Result<bool, KvError> {
        check_key(key)?;
        let deleted = self.in_turn(app, async {
            match &self.backend {
                Backend::Memory(memory) => {
                    let mut memory = lock(memory);
                    let own = memory.private.get_mut(app);
                    Ok(own.is_some_and(|own| own.remove(key).is_some()))
                }
                Backend::Postgres(pool) => {
                    let delete =
                        sqlx::query("DELETE FROM neocloud.kv_entries WHERE app = $1 AND key = $2")
                            .bind(app.to_string())
                            .bind(key)
                            .execute(pool);
                    Ok(delete.await?.rows_affected() > 0)
                }
            }
        });
        deleted.await
    }

    /// Fails as [`Self::registry_put`] would now, and changes nothing. For an app that is not deployed yet: the host keeps the entry until it is, so that
    /// a deployment that fails leaves the entry of the version before.
    pub async fn validate_registry_put(
        &self,
        app: &Name,
        key: &str,
        value: &Value,
    ) -> Result<(), KvError> {
        encode_registry_entry(app, key, value)?;
        let is_shared = self.in_turn(app, async {
            match &self.backend {
                Backend::Memory(memory) => Ok(lock(memory).may_use_registry(app)),
                Backend::Postgres(pool) => {
                    let mut connection = pool.acquire().await?;
                    may_use_registry(&mut connection, app).await
                }
            }
        });
        is_shared.await?.then_some(()).ok_or(KvError::NotShared)
    }

    /// Only for the live version of an app, since it replaces what that has published. `key` is what the script gives, and has to be the name of the app.
    ///
    /// This checks everything again, because the owner can have stopped sharing since [`Self::validate_registry_put`].
    pub async fn registry_put(&self, app: &Name, key: &str, value: &Value) -> Result<(), KvError> {
        let value = encode_registry_entry(app, key, value)?;
        let is_shared = self.in_turn(app, async {
            match &self.backend {
                Backend::Memory(memory) => {
                    let mut memory = lock(memory);
                    let is_shared = memory.may_use_registry(app);
                    if is_shared {
                        memory.registry.insert(key.to_owned(), value);
                    }
                    Ok(is_shared)
                }
                Backend::Postgres(pool) => publish(pool, app, &value).await,
            }
        });
        is_shared.await?.then_some(()).ok_or(KvError::NotShared)
    }

    /// The names of apps with what they have published, in the order of the names. The owner gets those of all apps that are deployed, and any other app
    /// only its own.
    pub async fn registry_list(
        &self,
        app: &Name,
        limit: usize,
    ) -> Result<Vec<(String, Value)>, KvError> {
        let limit = limit.min(MOST_LISTED);
        let entries = self.in_turn(app, async {
            match &self.backend {
                Backend::Memory(memory) => {
                    let memory = lock(memory);
                    Ok(memory.may_use_registry(app).then(|| {
                        let entries = memory.registry.iter().take(limit);
                        entries
                            .map(|(name, value)| (name.clone(), value.clone()))
                            .collect::<Vec<_>>()
                    }))
                }
                Backend::Postgres(pool) => published(pool, app, limit).await,
            }
        });
        let entries = entries.await?.ok_or(KvError::NotShared)?.into_iter();
        entries
            .map(|(name, value)| Ok((name, decode(&value)?)))
            .collect()
    }

    async fn in_turn<T>(
        &self,
        app: &Name,
        operation: impl Future<Output = sqlx::Result<T>>,
    ) -> Result<T, KvError> {
        let turn = self.turn_of(app);
        let done = timeout(LONGEST_OPERATION, async {
            let _turn = turn.lock().await;
            operation.await
        });
        match done.await {
            Ok(Ok(done)) => Ok(done),
            Ok(Err(error)) => Err(unavailable(error)),
            Err(_) => Err(unavailable("an operation took too long")),
        }
    }

    /// Whoever has it locked holds up the operations of this app.
    pub fn turn_of(&self, app: &Name) -> Arc<Turn<()>> {
        let mut turns = lock(&self.turns);
        // Only those that something holds.
        turns.retain(|_, turn| Arc::strong_count(turn) > 1);
        turns.entry(app.clone()).or_default().clone()
    }
}

/// For an operation that also waits for something outside of the store. If it is too late, it is dropped, so it begins no change afterwards.
pub async fn end_by<T>(
    deadline: Instant,
    operation: impl Future<Output = Result<T, KvError>>,
) -> Result<T, KvError> {
    let done = timeout_at(deadline, operation).await;
    done.unwrap_or_else(|_| Err(unavailable("an operation took too long")))
}

/// Only the operator sees why.
fn unavailable(problem: impl Display) -> KvError {
    // Goes on if nobody can read it.
    let _ = writeln!(io::stderr(), "key-value store: {problem}");
    KvError::Unavailable
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing panics while one is locked.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn owns_registry(app: &Name) -> bool {
    app.to_string() == REGISTRY_OWNER
}

/// `false` if there is no room for it.
fn put_in_memory(own: &mut BTreeMap<String, String>, key: &str, value: String) -> bool {
    let others = own.iter().filter(|(other, _)| *other != key);
    let (entries, bytes) = others.fold((0, 0), |(entries, bytes), (key, value)| {
        (entries + 1, bytes + key.len() + value.len())
    });
    let has_room = entries < MOST_ENTRIES && bytes + key.len() + value.len() <= MOST_BYTES;
    if has_room {
        own.insert(key.to_owned(), value);
    }
    has_room
}

/// `false` if there is no room for it.
async fn put_in_postgres(pool: &PgPool, app: &Name, key: &str, value: &str) -> sqlx::Result<bool> {
    let insert = "
        INSERT INTO neocloud.kv_entries (app, key, value)
        SELECT $1::text, $2::text, $3::text FROM (
            SELECT count(*) AS entries, coalesce(sum(octet_length(key) + octet_length(value)), 0) AS bytes
            FROM neocloud.kv_entries WHERE app = $1::text AND key <> $2::text
        ) AS others
        WHERE entries < $4 AND bytes + octet_length($2::text) + octet_length($3::text) <= $5
        ON CONFLICT (app, key) DO UPDATE SET value = excluded.value";
    let insert = sqlx::query(insert)
        .bind(app.to_string())
        .bind(key)
        .bind(value)
        .bind(MOST_ENTRIES as i64)
        .bind(MOST_BYTES as i64)
        .execute(pool);
    Ok(insert.await?.rows_affected() > 0)
}

/// `false` if the registry is not shared with the app.
async fn publish(pool: &PgPool, app: &Name, value: &str) -> sqlx::Result<bool> {
    let mut transaction = pool.begin().await?;
    if !owns_registry(app) {
        // No version becomes live until the end, so nothing is published after the owner has stopped sharing.
        sqlx::query("LOCK TABLE neocloud.versions IN SHARE MODE")
            .execute(&mut *transaction)
            .await?;
    }
    if !may_use_registry(&mut transaction, app).await? {
        return Ok(false);
    }
    let insert = "
        INSERT INTO neocloud.registry_entries (publisher, value) VALUES ($1, $2)
        ON CONFLICT (publisher) DO UPDATE SET value = excluded.value";
    sqlx::query(insert)
        .bind(app.to_string())
        .bind(value)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(true)
}

/// `None` if the registry is not shared with the app.
async fn published(
    pool: &PgPool,
    app: &Name,
    limit: usize,
) -> sqlx::Result<Option<Vec<(String, String)>>> {
    let mut connection = pool.acquire().await?;
    if !may_use_registry(&mut connection, app).await? {
        return Ok(None);
    }
    // An app that was removed leaves its entry.
    let select = r#"
        SELECT publisher, value FROM neocloud.registry_entries
        WHERE ($1 OR publisher = $2) AND EXISTS (SELECT FROM neocloud.versions WHERE app = publisher)
        ORDER BY publisher COLLATE "C" LIMIT $3"#;
    let entries = sqlx::query_as(select)
        .bind(owns_registry(app))
        .bind(app.to_string())
        .bind(limit as i64)
        .fetch_all(&mut *connection);
    entries.await.map(Some)
}

/// The owner always may, also before it is deployed. Any other app needs a share in the live manifest of the owner.
async fn may_use_registry(connection: &mut sqlx::PgConnection, app: &Name) -> sqlx::Result<bool> {
    if owns_registry(app) {
        return Ok(true);
    }
    let manifest = owners_manifest(connection).await?;
    Ok(shares_registry(manifest.as_deref(), app))
}

/// Of the live version. That is the kept one, because the owner may not have started yet.
async fn owners_manifest(connection: &mut sqlx::PgConnection) -> sqlx::Result<Option<Vec<u8>>> {
    let select = "
        SELECT content FROM neocloud.version_files
        WHERE app = $1 AND path = $2 AND octet_length(content) <= $3
            AND version = (SELECT number FROM neocloud.versions WHERE app = $1 ORDER BY live_order DESC LIMIT 1)";
    sqlx::query_scalar(select)
        .bind(REGISTRY_OWNER)
        .bind(MANIFEST)
        .bind(LARGEST_MANIFEST)
        .fetch_optional(connection)
        .await
}

/// `"share"` is `"*"` or a list of names. Anything else shares nothing.
fn shares_registry(manifest: Option<&[u8]>, app: &Name) -> bool {
    let manifest = manifest.and_then(|manifest| serde_json::from_slice::<Value>(manifest).ok());
    let share = manifest
        .as_ref()
        .and_then(|manifest| manifest.pointer("/resources/kv/registry/share"));
    match share {
        Some(Value::String(all)) => all == "*",
        Some(Value::Array(names)) => {
            let app = app.to_string();
            names.iter().all(Value::is_string)
                && names.iter().any(|name| name.as_str() == Some(app.as_str()))
        }
        _ => false,
    }
}

pub fn check_key(key: &str) -> Result<(), KvError> {
    let is_key = (1..=LONGEST_KEY).contains(&key.len()) && !key.contains('\0');
    is_key.then_some(()).ok_or(KvError::Key)
}

/// Fails for any key but the name of the app.
fn encode_registry_entry(app: &Name, key: &str, value: &Value) -> Result<String, KvError> {
    if key != app.to_string() {
        return Err(KvError::NotOwnKey);
    }
    encode(value, LARGEST_REGISTRY_ENTRY)
}

fn encode(value: &Value, most: usize) -> Result<String, KvError> {
    if !is_within(value, DEEPEST_VALUE) {
        return Err(KvError::TooDeep);
    }
    let mut json = Limited {
        bytes: Vec::new(),
        most,
    };
    // Nothing else can fail in a `Value`.
    serde_json::to_writer(&mut json, value).map_err(|_| KvError::TooLarge(most))?;
    String::from_utf8(json.bytes).map_err(unavailable)
}

fn decode(json: &str) -> Result<Value, KvError> {
    serde_json::from_str(json).map_err(unavailable)
}

/// Goes no deeper than `depth` itself.
fn is_within(value: &Value, depth: usize) -> bool {
    let is_inside = |value| depth > 0 && is_within(value, depth - 1);
    match value {
        Value::Array(values) => depth > 0 && values.iter().all(is_inside),
        Value::Object(values) => depth > 0 && values.values().all(is_inside),
        _ => true,
    }
}

/// Fails instead of growing past `most`.
struct Limited {
    bytes: Vec<u8>,
    most: usize,
}

impl Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.most - self.bytes.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(all(test, unix))]
#[path = "../../app-databases/tests/features/server.rs"]
mod postgresql;

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn name(name: &str) -> Name {
        Name::new(name).unwrap()
    }

    /// The same for both backends.
    async fn check_private_values(store: &KvStore) {
        let [shop, blog] = ["shop", "blog"].map(name);
        let value =
            json!({ "list": [], "object": {}, "null": null, "text": "\0\u{e4}", "number": 1.5 });
        assert_eq!(store.get(&shop, "a").await, Ok(None));
        store.put(&shop, "a", &json!(1)).await.unwrap();
        store.put(&shop, "a", &value).await.unwrap();
        store.put(&shop, "null", &Value::Null).await.unwrap();
        assert_eq!(store.get(&shop, "a").await, Ok(Some(value)));
        assert_eq!(store.get(&shop, "null").await, Ok(Some(Value::Null)));

        // Another app has the same key for itself, whatever it is called.
        for other in [&blog, &name(REGISTRY_OWNER)] {
            assert_eq!(store.get(other, "a").await, Ok(None));
            assert_eq!(store.delete(other, "a").await, Ok(false));
        }
        store.put(&blog, "a", &json!(2)).await.unwrap();
        assert_eq!(store.delete(&shop, "a").await, Ok(true));
        assert_eq!(store.delete(&shop, "a").await, Ok(false));
        assert_eq!(store.get(&shop, "a").await, Ok(None));
        assert_eq!(store.get(&blog, "a").await, Ok(Some(json!(2))));

        // No SQL.
        let quoted = "'; DROP TABLE neocloud.kv_entries; --";
        store.put(&shop, quoted, &json!(quoted)).await.unwrap();
        assert_eq!(store.get(&shop, quoted).await, Ok(Some(json!(quoted))));
    }

    /// The same for both backends.
    async fn check_room(store: &KvStore) {
        let [large, many] = ["large", "many"].map(name);
        let value = json!("a".repeat(LARGEST_VALUE - 2));
        // The keys do not fit in beside the last one.
        let most = MOST_BYTES / LARGEST_VALUE - 1;
        for number in 0..most {
            let put = store.put(&large, &number.to_string(), &value).await;
            assert_eq!(put, Ok(()), "{number}");
        }
        assert_eq!(store.put(&large, "more", &value).await, Err(KvError::Full));
        assert_eq!(store.get(&large, "more").await, Ok(None));
        // One that is there makes room for itself.
        assert_eq!(store.put(&large, "0", &value).await, Ok(()));

        for number in 0..MOST_ENTRIES {
            let put = store.put(&many, &number.to_string(), &json!(1)).await;
            assert_eq!(put, Ok(()), "{number}");
        }
        assert_eq!(
            store.put(&many, "more", &json!(1)).await,
            Err(KvError::Full)
        );
        assert_eq!(store.put(&many, "0", &json!(2)).await, Ok(()));
        assert_eq!(store.delete(&many, "1").await, Ok(true));
        assert_eq!(store.put(&many, "more", &json!(1)).await, Ok(()));
    }

    #[tokio::test]
    async fn memory_keeps_values_for_each_app_within_its_limits() {
        let store = KvStore::in_memory();
        check_private_values(&store).await;
        check_room(&store).await;
    }

    #[tokio::test]
    async fn keys_and_values_have_limits() {
        let store = KvStore::in_memory();
        let shop = name("shop");
        let longest = "a".repeat(LONGEST_KEY);
        assert_eq!(store.put(&shop, &longest, &json!(1)).await, Ok(()));
        for key in ["", "a\0", &format!("{longest}a")] {
            assert_eq!(store.get(&shop, key).await, Err(KvError::Key));
            assert_eq!(store.put(&shop, key, &json!(1)).await, Err(KvError::Key));
            assert_eq!(store.delete(&shop, key).await, Err(KvError::Key));
        }

        let nested = |depth| (0..depth).fold(json!(1), |value, _| json!([value]));
        let deepest = nested(DEEPEST_VALUE);
        assert_eq!(store.put(&shop, "a", &deepest).await, Ok(()));
        assert_eq!(store.get(&shop, "a").await, Ok(Some(deepest)));
        let deeper = store.put(&shop, "a", &nested(DEEPEST_VALUE + 1)).await;
        assert_eq!(deeper, Err(KvError::TooDeep));

        // With the quotes, and what JSON writes for a zero.
        let most_zeros = (LARGEST_VALUE - 2) / 6;
        let escaped = json!("\0".repeat(most_zeros));
        assert_eq!(store.put(&shop, "a", &escaped).await, Ok(()));
        assert_eq!(store.get(&shop, "a").await, Ok(Some(escaped)));
        let larger = json!("a".repeat(LARGEST_VALUE - 1));
        let larger_escaped = json!("\0".repeat(most_zeros + 1));
        for value in [larger, larger_escaped] {
            let put = store.put(&shop, "a", &value).await;
            assert_eq!(put, Err(KvError::TooLarge(LARGEST_VALUE)));
        }
    }

    #[tokio::test]
    async fn in_memory_only_the_owner_has_the_registry() {
        let store = KvStore::in_memory();
        let [apps, notes] = [REGISTRY_OWNER, "notes"].map(name);
        let valid = store
            .validate_registry_put(&apps, "apps", &json!("me"))
            .await;
        assert_eq!(valid, Ok(()));
        // That has put nothing there.
        assert_eq!(store.registry_list(&apps, 10).await, Ok(Vec::new()));
        store
            .registry_put(&apps, "apps", &json!("me"))
            .await
            .unwrap();
        let expected = vec![("apps".to_owned(), json!("me"))];
        assert_eq!(store.registry_list(&apps, 10).await, Ok(expected));
        let put = store.registry_put(&notes, "notes", &json!(1)).await;
        assert_eq!(put, Err(KvError::NotShared));
        let valid = store
            .validate_registry_put(&notes, "notes", &json!(1))
            .await;
        assert_eq!(valid, Err(KvError::NotShared));
        let list = store.registry_list(&notes, 10).await;
        assert_eq!(list, Err(KvError::NotShared));
    }

    #[tokio::test]
    async fn in_a_test_any_app_has_a_registry_for_its_own_entry() {
        let store = KvStore::for_one_test();
        let notes = name("notes");
        let value = json!("me");
        let valid = store.validate_registry_put(&notes, "notes", &value).await;
        assert_eq!(valid, Ok(()));
        assert_eq!(store.registry_list(&notes, 10).await, Ok(Vec::new()));
        assert_eq!(store.registry_put(&notes, "notes", &value).await, Ok(()));
        let other = store.registry_put(&notes, "apps", &value).await;
        assert_eq!(other, Err(KvError::NotOwnKey));
        let own = vec![("notes".to_owned(), value)];
        assert_eq!(store.registry_list(&notes, 10).await, Ok(own));
    }

    #[test]
    fn only_all_or_a_name_in_a_list_shares_the_registry() {
        let shares = |share: Value| {
            let manifest = json!({ "resources": { "kv": { "registry": { "share": share } } } });
            shares_registry(Some(manifest.to_string().as_bytes()), &name("notes"))
        };
        for share in [json!("*"), json!(["notes"]), json!(["chats", "notes"])] {
            assert!(shares(share.clone()), "{share}");
        }
        for share in [
            json!("notes"),
            json!(["*"]),
            json!(["notes-2"]),
            json!(["notes", 1]),
            json!([]),
            json!(true),
            json!({ "notes": true }),
            Value::Null,
        ] {
            assert!(!shares(share.clone()), "{share}");
        }
        for manifest in [None, Some(&b"{"[..]), Some(b"{}")] {
            assert!(!shares_registry(manifest, &name("notes")));
        }
    }

    #[tokio::test]
    async fn an_operation_that_waits_too_long_ends_and_holds_up_no_other_app() {
        let store = KvStore::in_memory();
        let [shop, blog] = ["shop", "blog"].map(name);
        let stuck = store.in_turn(&shop, std::future::pending::<sqlx::Result<()>>());
        let value = json!(1);
        let other = store.put(&blog, "a", &value);
        let (stuck, other) = tokio::join!(stuck, other);
        assert_eq!((stuck, other), (Err(KvError::Unavailable), Ok(())));
        assert_eq!(store.put(&shop, "a", &json!(1)).await, Ok(()));
        assert_eq!(lock(&store.turns).len(), 1);
    }

    #[cfg(unix)]
    mod in_postgres {
        use sqlx::{Connection, PgConnection};

        use super::{super::postgresql::Server, *};
        use crate::{
            app::{App, AppFiles, MAIN, Version},
            deployments::{KeptRelease, NotStored, Store},
            feed::{Feed, Grants, Refusal, Staged},
            github::{self, Release, Source},
            policy::Policy,
            postgres::{CHANGES, Postgres},
        };

        async fn start() -> (Server, Postgres, KvStore) {
            let server = Server::start();
            let deployed = Postgres::new(server.administrator()).await.unwrap();
            let store = KvStore::postgres(server.administrator()).await.unwrap();
            (server, deployed, store)
        }

        fn app(app: &str, manifest: Option<Value>) -> App {
            let mut files = BTreeMap::from([(MAIN.to_owned(), Vec::new())]);
            if let Some(manifest) = manifest {
                files.insert(MANIFEST.to_owned(), manifest.to_string().into_bytes());
            }
            App::new(name(app), AppFiles::from(files)).unwrap()
        }

        async fn deploy(deployed: &Postgres, of: &str, manifest: Option<Value>) -> Version {
            let app = app(of, manifest);
            let policy = deployed.policy(&app.name).await.unwrap();
            let policy = policy.unwrap_or_else(|| Policy::new(app.name.clone()));
            let version = deployed.save(&app, &policy, None).await;
            version.ok().expect("not stored")
        }

        fn source() -> Source {
            Source::new("flying-dice/shop", "shop.tar.gz").unwrap()
        }

        /// Each change that gets a policy fails for `outdated`, and leaves `shop` as it is.
        async fn check_outdated(deployed: &Postgres, outdated: &Policy) {
            let shop = app("shop", None);
            let record = async || {
                let policy = deployed.policy(&shop.name).await.unwrap();
                policy.map(|policy| policy.to_record())
            };
            let versions = async || {
                let versions = deployed.versions(&shop.name).await.unwrap();
                let versions = versions.into_iter();
                versions
                    .map(|kept| (kept.version.number(), kept.live_at))
                    .collect::<Vec<_>>()
            };
            let feed = async || deployed.feed(&shop.name).await.unwrap();
            let before = (record().await, versions().await, feed().await);
            let put = deployed.put_policy(&shop.name, &mut outdated.clone()).await;
            assert!(matches!(put, Err(NotStored::Failed(_))));
            let source = source();
            let released = Feed::new(source.clone(), false);
            // By an operator, which would pause the feed, and from a release, which would replace it.
            for release in [None, Some((&released, &source, "v1"))] {
                let saved = deployed.save(&shop, outdated, release).await;
                assert!(matches!(saved, Err(NotStored::Failed(_))));
            }
            let live = deployed.make_live(&shop, Version::FIRST, outdated).await;
            assert!(matches!(live, Err(NotStored::Failed(_))));
            let after = (record().await, versions().await, feed().await);
            assert_eq!(after, before);
        }

        #[tokio::test]
        async fn an_outdated_policy_overwrites_nothing() {
            let (_server, deployed, _store) = start().await;
            let shop = name("shop");
            deploy(&deployed, "shop", None).await;
            let feed = Feed::new(source(), true);
            assert!(deployed.put_feed(&shop, &feed, None).await.is_ok());
            let first = deployed.policy(&shop).await.unwrap().unwrap();
            let mut current = first.clone();
            // The second one goes on from the first.
            for value in ["a", "b"] {
                current.set_plain("MODE", value).unwrap();
                assert!(deployed.put_policy(&shop, &mut current).await.is_ok());
            }
            check_outdated(&deployed, &first).await;
            // As read while there was none.
            check_outdated(&deployed, &Policy::new(shop.clone())).await;

            assert!(deployed.remove(&shop).await.is_ok());
            check_outdated(&deployed, &current).await;
            let mut none = Policy::new(shop.clone());
            let put = deployed.put_policy(&shop, &mut none).await;
            assert!(matches!(put, Err(NotStored::Failed(_))));

            // The new app has the same record as the first one had.
            deploy(&deployed, "shop", None).await;
            let again = deployed.policy(&shop).await.unwrap().unwrap();
            assert_eq!(again.to_record(), first.to_record());
            check_outdated(&deployed, &first).await;
        }

        #[tokio::test]
        async fn a_policy_is_read_after_the_change_before() {
            let (server, deployed, _store) = start().await;
            deploy(&deployed, "shop", None).await;
            let mut connection = PgConnection::connect_with(&server.administrator())
                .await
                .unwrap();
            // With this, a transaction sees only what was there at its first statement.
            sqlx::raw_sql(
                "ALTER DATABASE postgres SET default_transaction_isolation = 'repeatable read'",
            )
            .execute(&mut connection)
            .await
            .unwrap();
            let deployed = Arc::new(deployed);
            // One changes the policy, and one makes the first of its app.
            for (of, change) in [
                (
                    "shop",
                    r#"UPDATE neocloud.policies SET record = replace(record, '"revision":0', '"revision":7')"#,
                ),
                (
                    "blog",
                    r#"INSERT INTO neocloud.policies (app, record)
                    VALUES ('blog', '{"app":"blog","revision":7,"grants":null,"settings":{}}')"#,
                ),
            ] {
                let mut transaction = connection.begin().await.unwrap();
                sqlx::query("SELECT pg_advisory_xact_lock($1)")
                    .bind(CHANGES)
                    .execute(&mut *transaction)
                    .await
                    .unwrap();
                sqlx::raw_sql(change)
                    .execute(&mut *transaction)
                    .await
                    .unwrap();
                let reading = tokio::spawn({
                    let deployed = deployed.clone();
                    async move { deployed.policy(&name(of)).await }
                });
                tokio::time::sleep(Duration::from_millis(300)).await;
                assert!(!reading.is_finished(), "{of}");
                transaction.commit().await.unwrap();
                let policy = reading.await.unwrap().unwrap();
                assert_eq!(policy.unwrap().revision(), 7, "{of}");
            }
        }

        #[tokio::test]
        async fn a_feed_is_read_after_the_change_before() {
            let (server, deployed, _store) = start().await;
            let shop = name("shop");
            let feed = Feed::new(source(), true);
            let mut connection = PgConnection::connect_with(&server.administrator())
                .await
                .unwrap();
            let mut transaction = connection.begin().await.unwrap();
            sqlx::query("SELECT pg_advisory_xact_lock($1)")
                .bind(CHANGES)
                .execute(&mut *transaction)
                .await
                .unwrap();
            sqlx::query("INSERT INTO neocloud.feeds (app, record) VALUES ($1, $2)")
                .bind(shop.to_string())
                .bind(feed.to_json().to_string())
                .execute(&mut *transaction)
                .await
                .unwrap();
            let reading = tokio::spawn(async move { deployed.feed(&shop).await });
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(!reading.is_finished());
            transaction.commit().await.unwrap();
            let kept = reading.await.unwrap().unwrap();
            assert_eq!(kept, Some((feed, None)));
        }

        #[tokio::test]
        async fn the_release_of_a_version_is_read_after_the_change_before() {
            let (server, deployed, _store) = start().await;
            let shop = name("shop");
            deploy(&deployed, "shop", None).await;
            let none = deployed.version_release(&shop, Version::FIRST).await;
            assert_eq!(none.unwrap(), None);
            let sha256 = github::hash(b"first");
            let mut connection = PgConnection::connect_with(&server.administrator())
                .await
                .unwrap();
            let mut transaction = connection.begin().await.unwrap();
            sqlx::query("SELECT pg_advisory_xact_lock($1)")
                .bind(CHANGES)
                .execute(&mut *transaction)
                .await
                .unwrap();
            sqlx::query(
                "INSERT INTO neocloud.version_releases (app, version, repository, asset, tag, sha256)
                VALUES ('shop', 1, 'flying-dice/shop', 'shop.tar.gz', 'v1', $1)",
            )
            .bind(&sha256)
            .execute(&mut *transaction)
            .await
            .unwrap();
            let reading =
                tokio::spawn(async move { deployed.version_release(&shop, Version::FIRST).await });
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(!reading.is_finished());
            transaction.commit().await.unwrap();
            let expected = KeptRelease {
                source: source(),
                tag: "v1".to_owned(),
                sha256: Some(sha256),
            };
            assert_eq!(reading.await.unwrap().unwrap(), Some(expected));
        }

        #[tokio::test]
        async fn a_version_of_an_operator_pauses_the_feed_and_a_release_replaces_it() {
            let (_server, deployed, _store) = start().await;
            let shop = app("shop", None);
            deploy(&deployed, "shop", None).await;
            let source = source();
            let feed = Feed::new(source.clone(), true);
            let is_paused = async || {
                let (feed, _) = deployed.feed(&shop.name).await.unwrap().unwrap();
                feed.summary()["paused"].clone()
            };
            assert!(deployed.put_feed(&shop.name, &feed, None).await.is_ok());
            let policy = deployed.policy(&shop.name).await.unwrap().unwrap();
            let live = deployed.make_live(&shop, Version::FIRST, &policy).await;
            assert!(live.is_ok());
            assert_eq!(is_paused().await, true);

            // To make a version live has not written the policy.
            let unknown = Some((&feed, &source, "v1"));
            let saved = deployed.save(&shop, &policy, unknown).await;
            assert!(matches!(saved, Err(NotStored::Failed(_))));
            assert_eq!(is_paused().await, true);
            let activated = activated();
            let release = Some((&activated, &source, "v1"));
            assert!(deployed.save(&shop, &policy, release).await.is_ok());
            assert_eq!(is_paused().await, false);
            deploy(&deployed, "shop", None).await;
            assert_eq!(is_paused().await, true);
        }

        fn release(content: &str) -> Release {
            Release {
                tag: "v1".to_owned(),
                archive: content.as_bytes().to_vec(),
            }
        }

        /// With `v1` live.
        fn activated() -> Feed {
            let first = release("first");
            let mut feed = Feed::new(source(), true);
            let staged = feed.stage(&source(), &first, Grants::default());
            assert_eq!(staged, Ok(Staged::New));
            feed.promote("v1", &github::hash(&first.archive)).unwrap();
            feed.activated("v1").unwrap();
            feed
        }

        /// Version 1 of `shop` is release `v1` of [`source`], and version 2 is by an operator. The feed has been at another source since, and knows nothing.
        async fn deploy_and_forget_release(deployed: &Postgres) -> App {
            let shop = app("shop", None);
            let source = source();
            let mut feed = activated();
            let policy = Policy::new(shop.name.clone());
            let saved = deployed.save(&shop, &policy, Some((&feed, &source, "v1")));
            assert!(saved.await.is_ok());
            deploy(deployed, "shop", None).await;
            let other = Source::new("flying-dice/other", "shop.tar.gz").unwrap();
            feed.change_source(other);
            feed.change_source(source);
            assert!(deployed.put_feed(&shop.name, &feed, None).await.is_ok());
            shop
        }

        #[tokio::test]
        async fn a_rollback_restores_the_release_after_its_source_was_another_one() {
            let (_server, deployed, _store) = start().await;
            let shop = deploy_and_forget_release(&deployed).await;
            let policy = deployed.policy(&shop.name).await.unwrap().unwrap();
            let live = deployed.make_live(&shop, Version::FIRST, &policy).await;
            assert!(live.is_ok());
            let (mut feed, archive) = deployed.feed(&shop.name).await.unwrap().unwrap();
            assert_eq!(archive, None);
            assert_eq!(feed.summary()["live"], "v1");
            let staged = feed.stage(&source(), &release("first"), Grants::default());
            assert_eq!(staged, Ok(Staged::Repeated));
        }

        #[tokio::test]
        async fn a_rollback_to_a_replaced_tag_changes_nothing() {
            let (_server, deployed, _store) = start().await;
            let shop = deploy_and_forget_release(&deployed).await;
            let (mut feed, _) = deployed.feed(&shop.name).await.unwrap().unwrap();
            let replaced = release("replaced");
            let staged = feed.stage(&source(), &replaced, Grants::default());
            assert_eq!(staged, Ok(Staged::New));
            let archive = Some(replaced.archive.as_slice());
            assert!(deployed.put_feed(&shop.name, &feed, archive).await.is_ok());

            let before = deployed.live().await.unwrap();
            let policy = deployed.policy(&shop.name).await.unwrap().unwrap();
            let live = deployed.make_live(&shop, Version::FIRST, &policy).await;
            let Err(NotStored::Failed(problem)) = live else {
                panic!("the tag has two contents");
            };
            // Not in an error of the database, so that the API can tell it from one.
            let refusal = problem.downcast_ref::<Refusal>();
            assert_eq!(refusal, Some(&Refusal::TagReplaced), "{problem}");
            assert_eq!(deployed.live().await.unwrap(), before);
            let kept = deployed.feed(&shop.name).await.unwrap();
            assert_eq!(kept, Some((feed, Some(replaced.archive))));
        }

        #[tokio::test]
        async fn a_release_from_before_digests_can_be_gone_back_to() {
            let (server, deployed, _store) = start().await;
            let shop = deploy_and_forget_release(&deployed).await;
            let mut connection = PgConnection::connect_with(&server.administrator())
                .await
                .unwrap();
            sqlx::raw_sql("ALTER TABLE neocloud.version_releases DROP COLUMN sha256")
                .execute(&mut connection)
                .await
                .unwrap();
            let deployed = Postgres::new(server.administrator()).await.unwrap();
            let policy = deployed.policy(&shop.name).await.unwrap().unwrap();
            let live = deployed.make_live(&shop, Version::FIRST, &policy).await;
            assert!(live.is_ok());
            let (feed, _) = deployed.feed(&shop.name).await.unwrap().unwrap();
            // Nothing says which content it had.
            assert_eq!(feed.summary()["live"], Value::Null);
            assert_eq!(feed.summary()["paused"], true);
        }

        #[tokio::test]
        async fn a_database_from_before_stamps_and_feeds_gets_both() {
            let (server, deployed, _store) = start().await;
            let shop = name("shop");
            deploy(&deployed, "shop", None).await;
            let before = deployed.policy(&shop).await.unwrap().unwrap();
            let mut connection = PgConnection::connect_with(&server.administrator())
                .await
                .unwrap();
            sqlx::raw_sql(
                "ALTER TABLE neocloud.policies DROP COLUMN written;
                DROP SEQUENCE neocloud.policy_writes;
                DROP TABLE neocloud.feeds, neocloud.version_releases",
            )
            .execute(&mut connection)
            .await
            .unwrap();

            // The second start changes nothing.
            let mut stamps = Vec::new();
            for _ in 0..2 {
                let deployed = Postgres::new(server.administrator()).await.unwrap();
                let policy = deployed.policy(&shop).await.unwrap().unwrap();
                assert_eq!(policy.to_record(), before.to_record());
                stamps.push(policy.stamp().unwrap());
            }
            assert_eq!(stamps[0], stamps[1]);
            let mut policy = deployed.policy(&shop).await.unwrap().unwrap();
            policy.set_plain("MODE", "a").unwrap();
            assert!(deployed.put_policy(&shop, &mut policy).await.is_ok());
            assert!(deployed.feed(&shop).await.unwrap().is_none());
            let feed = Feed::new(source(), true);
            assert!(deployed.put_feed(&shop, &feed, None).await.is_ok());
            let kept = deployed.feed(&shop).await.unwrap();
            assert_eq!(kept, Some((feed, None)));
        }

        fn sharing(share: Value) -> Option<Value> {
            let resources = json!({ "kv": { "registry": { "share": share } } });
            Some(json!({ "app": REGISTRY_OWNER, "resources": resources }))
        }

        #[tokio::test]
        async fn values_stay_within_limits_and_after_a_restart() {
            let (server, _deployed, store) = start().await;
            check_private_values(&store).await;
            check_room(&store).await;
            drop(store);
            let store = KvStore::postgres(server.administrator()).await.unwrap();
            assert_eq!(store.get(&name("blog"), "a").await, Ok(Some(json!(2))));
        }

        #[tokio::test]
        async fn the_registry_follows_what_its_live_owner_shares() {
            let (server, deployed, store) = start().await;
            let [apps, notes, chats] = [REGISTRY_OWNER, "notes", "chats"].map(name);
            let put = async |app: &Name, value: Value| {
                store.registry_put(app, &app.to_string(), &value).await
            };
            let entry = |app: &str, value: Value| (app.to_owned(), value);

            // Before the first deployment of the owner, which alone can use it then.
            assert_eq!(store.registry_list(&apps, 1000).await, Ok(Vec::new()));
            assert_eq!(put(&notes, json!(1)).await, Err(KvError::NotShared));

            let all = deploy(&deployed, "apps", sharing(json!("*"))).await;
            // Only what is deployed is shown.
            assert_eq!(put(&notes, json!(1)).await, Ok(()));
            assert_eq!(store.registry_list(&apps, 1000).await, Ok(Vec::new()));
            deploy(&deployed, "notes", None).await;
            assert_eq!(put(&notes, json!(2)).await, Ok(()));
            deploy(&deployed, "chats", None).await;
            assert_eq!(put(&chats, json!(3)).await, Ok(()));
            let both = vec![entry("chats", json!(3)), entry("notes", json!(2))];
            assert_eq!(store.registry_list(&apps, 1000).await, Ok(both));
            assert_eq!(store.registry_list(&apps, 1).await.unwrap().len(), 1);
            let own = vec![entry("notes", json!(2))];
            assert_eq!(store.registry_list(&notes, 1000).await, Ok(own));

            let other = store.registry_put(&notes, "chats", &json!(4)).await;
            assert_eq!(other, Err(KvError::NotOwnKey));
            let large = put(&notes, json!("a".repeat(LARGEST_REGISTRY_ENTRY))).await;
            assert_eq!(large, Err(KvError::TooLarge(LARGEST_REGISTRY_ENTRY)));
            // Not with the values of its own.
            assert_eq!(store.get(&notes, "notes").await, Ok(None));
            assert_eq!(store.get(&apps, "notes").await, Ok(None));

            deploy(&deployed, "apps", sharing(json!(["chats"]))).await;
            assert_eq!(put(&notes, json!(5)).await, Err(KvError::NotShared));
            let list = store.registry_list(&notes, 1000).await;
            assert_eq!(list, Err(KvError::NotShared));
            assert_eq!(put(&chats, json!(5)).await, Ok(()));
            // An older version is live again.
            let owner = deployed.load(&apps, all).await.unwrap().unwrap();
            let policy = deployed.policy(&apps).await.unwrap().unwrap();
            assert!(deployed.make_live(&owner, all, &policy).await.is_ok());
            assert_eq!(put(&notes, json!(6)).await, Ok(()));
            deploy(&deployed, "apps", None).await;
            assert_eq!(put(&notes, json!(7)).await, Err(KvError::NotShared));

            // The owner needs no share, and does not show what is gone. A restart changes nothing.
            assert!(deployed.remove(&chats).await.is_ok());
            let store = KvStore::postgres(server.administrator()).await.unwrap();
            let left = vec![entry("notes", json!(6))];
            assert_eq!(store.registry_list(&apps, 1000).await, Ok(left));
        }

        #[tokio::test]
        async fn a_check_before_a_deployment_leaves_the_live_entry() {
            let (_server, deployed, store) = start().await;
            let [apps, notes] = [REGISTRY_OWNER, "notes"].map(name);
            let new = json!("new");
            let early = store.validate_registry_put(&notes, "notes", &new).await;
            assert_eq!(early, Err(KvError::NotShared));
            // The owner needs no version of its own for this.
            let owner = store.validate_registry_put(&apps, "apps", &new).await;
            assert_eq!(owner, Ok(()));

            deploy(&deployed, "apps", sharing(json!("*"))).await;
            deploy(&deployed, "notes", None).await;
            let live = json!("live");
            store.registry_put(&notes, "notes", &live).await.unwrap();
            let large = json!("a".repeat(LARGEST_REGISTRY_ENTRY));
            let too_large = Err(KvError::TooLarge(LARGEST_REGISTRY_ENTRY));
            for (key, value, expected) in [
                ("notes", &new, Ok(())),
                ("apps", &new, Err(KvError::NotOwnKey)),
                ("notes", &large, too_large),
            ] {
                let valid = store.validate_registry_put(&notes, key, value).await;
                assert_eq!(valid, expected, "{key}");
            }
            let entries = Ok(vec![("notes".to_owned(), live)]);
            assert_eq!(store.registry_list(&apps, 1000).await, entries);

            // What was valid is not any more once the owner has stopped sharing.
            deploy(&deployed, "apps", sharing(json!([]))).await;
            let valid = store.validate_registry_put(&notes, "notes", &new).await;
            assert_eq!(valid, Err(KvError::NotShared));
            let put = store.registry_put(&notes, "notes", &new).await;
            assert_eq!(put, Err(KvError::NotShared));
            assert_eq!(store.registry_list(&apps, 1000).await, entries);
        }

        #[tokio::test]
        async fn nothing_is_published_while_the_owner_stops_sharing() {
            let (server, deployed, store) = start().await;
            deploy(&deployed, "apps", sharing(json!("*"))).await;
            let mut connection = PgConnection::connect_with(&server.administrator())
                .await
                .unwrap();
            let mut change = connection.begin().await.unwrap();
            // As a deployment that is not at its end yet.
            sqlx::query(
                "INSERT INTO neocloud.versions (app, number, live_order) VALUES ('apps', 2, 2)",
            )
            .execute(&mut *change)
            .await
            .unwrap();
            let store = Arc::new(store);
            let publishing = tokio::spawn({
                let store = store.clone();
                async move {
                    let notes = name("notes");
                    store.registry_put(&notes, "notes", &json!(1)).await
                }
            });
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(!publishing.is_finished());
            change.commit().await.unwrap();
            assert_eq!(publishing.await.unwrap(), Err(KvError::NotShared));
        }

        #[tokio::test]
        async fn the_login_of_an_app_cannot_read_the_tables() {
            let (server, _deployed, _store) = start().await;
            let databases = app_databases::AppDatabases::new(server.administrator());
            let app = databases.open("shop").await.unwrap();
            // Even in the database that has them.
            for (database, table) in [
                ("neocloud_app_shop", "kv_entries"),
                ("postgres", "kv_entries"),
                ("postgres", "registry_entries"),
            ] {
                let options = app.clone().database(database);
                let mut connection = PgConnection::connect_with(&options).await.unwrap();
                let select = format!("SELECT * FROM neocloud.{table}");
                let read = sqlx::query(sqlx::AssertSqlSafe(select)).execute(&mut connection);
                assert!(read.await.is_err(), "{database} {table}");
            }
        }

        #[tokio::test]
        async fn a_lost_database_is_not_described_to_scripts() {
            let (server, _deployed, store) = start().await;
            drop(server);
            let error = store.get(&name("shop"), "a").await.unwrap_err();
            assert_eq!(error, KvError::Unavailable);
            let text = error.to_string().to_lowercase();
            for word in ["postgres", "sql", "socket", "connection", "neocloud."] {
                assert!(!text.contains(word), "{text}");
            }
        }

        /// As the thread of a VM does, which is none of the runtime's.
        #[test]
        fn another_thread_can_wait_for_an_operation() {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let (_server, _deployed, store) = runtime.block_on(start());
            let handle = runtime.handle().clone();
            let waiting = std::thread::spawn(move || {
                let shop = name("shop");
                handle.block_on(store.put(&shop, "a", &json!(1))).unwrap();
                let value = handle.block_on(store.get(&shop, "a"));
                handle.block_on(async { drop(store) });
                value
            });
            assert_eq!(waiting.join().unwrap(), Ok(Some(json!(1))));
        }
    }
}
