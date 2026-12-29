use std::{
    collections::HashMap,
    io,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
};

use sqlx::{
    Connection, Executor, PgPool,
    postgres::{PgConnectOptions, PgConnection, PgPoolOptions},
};
use tokio::runtime::{Builder, Runtime};

use crate::error::Error;

/// Runs what waits for PostgreSQL. This library has a copy of tokio of its own, so it cannot use a runtime of `neoc`.
static RUNTIME: LazyLock<io::Result<Runtime>> = LazyLock::new(|| {
    Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("sqlx")
        .enable_all()
        .build()
});

/// The pools that scripts open stay until the process ends: nothing tells when no script has one any more.
static POOLS: LazyLock<Mutex<Pools>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct Pools {
    /// Nobody can guess a key, so no script gets at a pool whose address it does not know.
    by_key: HashMap<String, Entry>,
    /// The same address gives the same pool, so a script can connect as often as it likes, also in several VMs.
    /// These are the keys.
    by_url: HashMap<String, String>,
}

#[derive(Clone)]
struct Entry {
    pool: PgPool,
    /// For the rows of one query. In a pool with a limit, no message from PostgreSQL may be larger either.
    most_bytes: usize,
}

/// Fails if there is no connection.
pub fn connect(url: &str) -> Result<String, Error> {
    let pool = connect_lazy(url)?;
    with_connection(&pool, async |_, _| Ok(()))?;
    Ok(pool)
}

/// Only fails for a wrong address. The first query connects.
pub fn connect_lazy(url: &str) -> Result<String, Error> {
    let mut pools = pools();
    if let Some(key) = pools.by_url.get(url) {
        return Ok(key.clone());
    }
    let key = pools.add(url.parse()?, usize::MAX)?;
    pools.by_url.insert(url.to_owned(), key.clone());
    Ok(key)
}

impl Pools {
    /// Returns the key.
    fn add(&mut self, options: PgConnectOptions, most_bytes: usize) -> Result<String, Error> {
        let _entered = runtime()?.enter();
        let pool = PgPoolOptions::new()
            .max_connections(Pool::CONNECTIONS)
            .after_release(|connection, _| Box::pin(async { reset(connection).await }))
            // A connection keeps no statements, since a script could fill the memory of a server with them, or remove them itself.
            .connect_lazy_with(
                options
                    .statement_cache_capacity(0)
                    .max_message_size(most_bytes),
            );
        let key = random_key()?;
        self.by_key.insert(key.clone(), Entry { pool, most_bytes });
        Ok(key)
    }
}

/// A pool that a program opens for its scripts. When this is dropped, it takes no more queries, and closes after those that run.
pub struct Pool {
    key: String,
}

impl Pool {
    /// So many queries run at once. More wait, each on the thread that it was called on.
    pub const CONNECTIONS: u32 = 10;

    /// The first query connects. One whose rows have more than `most_bytes` is an error, and so is one for which PostgreSQL sends a larger message,
    /// before there is room made for it. Each of the [`Self::CONNECTIONS`] can have so much on the way.
    pub fn new(options: PgConnectOptions, most_bytes: usize) -> Result<Self, Error> {
        let key = pools().add(options, most_bytes)?;
        Ok(Self { key })
    }

    /// What the functions of [`queries`](crate::queries) take. Whoever has it can use the pool.
    pub fn key(&self) -> &str {
        &self.key
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        let entry = pools().by_key.remove(&self.key);
        if let (Some(Entry { pool, .. }), Ok(runtime)) = (entry, runtime()) {
            runtime.spawn(async move { pool.close().await });
        }
    }
}

/// Whoever gets the connection next must find nothing of the script before.
/// sqlx only knows of transactions that it began itself.
async fn reset(connection: &mut PgConnection) -> Result<bool, sqlx::Error> {
    // `ROLLBACK` alone would put a warning into PostgreSQL's log whenever there is no transaction, so nearly always. After an error in a
    // transaction, `BEGIN` fails, and then the pool closes the connection.
    // The rest is what `DISCARD ALL` does, which cannot be in one message with others.
    let statements = "BEGIN; ROLLBACK; CLOSE ALL; SET SESSION AUTHORIZATION DEFAULT; RESET ALL; DEALLOCATE ALL; UNLISTEN *; \
        SELECT pg_advisory_unlock_all(); DISCARD PLANS; DISCARD TEMP; DISCARD SEQUENCES";
    connection.execute(statements).await?;
    // They would stay as large as the largest query and row.
    connection.shrink_buffers();
    Ok(true)
}

fn random_key() -> Result<String, Error> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(Error::Random)?;
    Ok(format!("{:032x}", u128::from_ne_bytes(bytes)))
}

/// Waits until a connection of this pool is free, and gives it back afterwards. `run` also gets how many bytes the rows may have.
pub fn with_connection<R>(
    pool: &str,
    run: impl AsyncFnOnce(&mut PgConnection, usize) -> Result<R, Error>,
) -> Result<R, Error> {
    let entry = pools().by_key.get(pool).cloned();
    let Entry { pool, most_bytes } = entry.ok_or(Error::NoPool)?;
    runtime()?.block_on(async {
        let mut connection = pool.acquire().await?;
        let result = run(&mut connection, most_bytes).await;
        if let Err(Error::MessageTooLarge(_) | Error::Sqlx(sqlx::Error::Protocol(_))) = result {
            // The message is still on the way. Or, as after `COPY … FROM STDIN`, PostgreSQL still waits for data.
            // Nothing else could ever use this connection.
            drop(connection.detach());
        }
        result
    })
}

fn runtime() -> Result<&'static Runtime, Error> {
    RUNTIME.as_ref().map_err(Error::Runtime)
}

fn pools() -> MutexGuard<'static, Pools> {
    // Nothing panics while it is changed.
    POOLS.lock().unwrap_or_else(PoisonError::into_inner)
}
