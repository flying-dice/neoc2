use std::{
    collections::HashMap,
    io,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
};

use sqlx::{
    Executor, PgPool,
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
    by_key: HashMap<String, PgPool>,
    /// The same address gives the same pool, so a script can connect as often as it likes, also in several VMs.
    /// These are the keys.
    by_url: HashMap<String, String>,
}

/// Fails if there is no connection.
pub fn connect(url: &str) -> Result<String, Error> {
    let pool = connect_lazy(url)?;
    with_connection(&pool, async |_| Ok(()))?;
    Ok(pool)
}

/// Only fails for a wrong address. The first query connects.
pub fn connect_lazy(url: &str) -> Result<String, Error> {
    let mut pools = pools();
    if let Some(key) = pools.by_url.get(url) {
        return Ok(key.clone());
    }
    let key = pools.add(url.parse()?)?;
    pools.by_url.insert(url.to_owned(), key.clone());
    Ok(key)
}

impl Pools {
    /// Returns the key.
    fn add(&mut self, options: PgConnectOptions) -> Result<String, Error> {
        let _entered = runtime()?.enter();
        let pool = PgPoolOptions::new()
            .after_release(|connection, _| Box::pin(async { end_transaction(connection).await }))
            .connect_lazy_with(options);
        let key = random_key()?;
        self.by_key.insert(key.clone(), pool);
        Ok(key)
    }
}

/// A pool that a program opens for its scripts. When this is dropped, it takes no more queries, and closes after those that run.
pub struct Pool {
    key: String,
}

impl Pool {
    /// The first query connects.
    pub fn new(options: PgConnectOptions) -> Result<Self, Error> {
        let key = pools().add(options)?;
        Ok(Self { key })
    }

    /// What the functions of [`queries`](crate::queries) take. Whoever has it can use the pool.
    pub fn key(&self) -> &str {
        &self.key
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        let pool = pools().by_key.remove(&self.key);
        if let (Some(pool), Ok(runtime)) = (pool, runtime()) {
            runtime.spawn(async move { pool.close().await });
        }
    }
}

/// For a script that began a transaction and did not end it: whoever gets the connection next must not be in it.
/// sqlx only knows of transactions that it began itself.
async fn end_transaction(connection: &mut PgConnection) -> Result<bool, sqlx::Error> {
    // `ROLLBACK` alone would put a warning into PostgreSQL's log whenever there is no transaction, so nearly always. After an error in a
    // transaction, `BEGIN` fails, and then the pool closes the connection.
    connection.execute("BEGIN; ROLLBACK").await?;
    Ok(true)
}

fn random_key() -> Result<String, Error> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(Error::Random)?;
    Ok(format!("{:032x}", u128::from_ne_bytes(bytes)))
}

/// Waits until a connection of this pool is free, and gives it back afterwards.
pub fn with_connection<R>(
    pool: &str,
    run: impl AsyncFnOnce(&mut PgConnection) -> Result<R, Error>,
) -> Result<R, Error> {
    let pool = pools().by_key.get(pool).cloned();
    let pool = pool.ok_or(Error::NoPool)?;
    runtime()?.block_on(async {
        let mut connection = pool.acquire().await?;
        let result = run(&mut connection).await;
        if let Err(Error::Sqlx(sqlx::Error::Protocol(_))) = result {
            // As after `COPY … FROM STDIN`: PostgreSQL still waits for data, and nothing else could ever use this connection.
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
