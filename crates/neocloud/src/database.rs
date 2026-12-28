//! `@sqlx` for apps: the module of `sqlx-module`, except that `connect` leads to the app's own database, whatever address a script gives it.

use std::{
    cell::RefCell,
    fmt::{self, Display, Formatter},
    path::Path,
    sync::{Arc, OnceLock},
};

use neoc_module::{ErrorCode, interface};
use sqlx_module::Pool;

/// Where the files of the module are for scripts, as those of Lute's library are under `@lute`.
pub const FOLDER: &str = "@sqlx";
const NATIVE: &str = "@sqlx/native.luau";

thread_local! {
    /// The one of the app whose VM this thread runs.
    static POOL: RefCell<Option<Arc<Pool>>> = const { RefCell::new(None) };
}

/// Runs scripts whose `connect` leads to this pool.
pub fn connect<R>(pool: Option<Arc<Pool>>, run: impl FnOnce() -> R) -> R {
    POOL.set(pool);
    let result = run();
    POOL.set(None);
    result
}

/// The path of this file as [`FOLDER`] has it, and its source.
pub fn find(path: &Path) -> Option<(String, &'static str)> {
    let name = path.strip_prefix(FOLDER).ok()?;
    let mut files = sqlx_module::FILES.into_iter();
    let (name, source) = files.find(|(file, _)| Path::new(file) == name)?;
    Some((format!("{FOLDER}/{name}"), source))
}

/// Whether the functions of [`module`] take the place of this file.
pub fn is_native(path: &Path) -> bool {
    path == Path::new(NATIVE)
}

/// No script can open another pool with these functions, and none can guess the key of one.
pub fn module() -> &'static interface::Module {
    static MODULE: OnceLock<&interface::Module> = OnceLock::new();
    MODULE.get_or_init(|| {
        sqlx_module::queries()
            .function("connect", key_for)
            .function("connect_lazy", key_for)
            .into_library()
    })
}

/// Neither of the two waits: the first query connects.
fn key_for(_url: &str) -> Result<String, NoDatabase> {
    POOL.with_borrow(|pool| pool.as_ref().map(|pool| pool.key().to_owned()))
        .ok_or(NoDatabase)
}

struct NoDatabase;

impl Display for NoDatabase {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "this NeoCloud has no database for apps, because `{}` is not set",
            crate::DATABASE_VARIABLE
        )
    }
}

/// As sqlx has it for a wrong address.
impl ErrorCode for NoDatabase {
    fn code(&self) -> &str {
        "configuration"
    }
}
