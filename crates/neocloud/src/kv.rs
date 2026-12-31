//! What `luau/neocloud/kv.luau` and `luau/platform/registry.luau` call: the app's own keys and values, and the registry, with JSON for the values.
//!
//! No script says which app it is of. [`services::current`] knows that, and checks what the manifest asks for. It also limits how many operations an app has
//! at once and how long each takes.

use std::fmt::{self, Display, Formatter};

use luau_vm::{ErrorCode, Module, Offer, TextError};
use serde_json::{Map, Value};

use crate::{
    json::{self, Found},
    kv_store::{KvError, check_key},
    library::module,
    services,
};

pub const MODULE: Module = module(c"@neocloud-host/kv", || {
    vec![
        Offer::new(c"is_nearly_full", json::is_nearly_full),
        Offer::new_async(c"get", get),
        Offer::new_async(c"put", put),
        Offer::new_async(c"delete", delete),
        Offer::new_async(c"registry_put", registry_put),
        Offer::new_async(c"registry_list", registry_list),
    ]
});

/// As in `src/kv_store.rs`, which has the last word. These are for refusing a value before anything is made from it.
const LARGEST_VALUE: usize = 256 << 10;
const LARGEST_REGISTRY_ENTRY: usize = 8 << 10;

/// `nil` for what is not there, and also for a `null`.
async fn get(key: &[u8]) -> Result<Option<Found>, Failure> {
    let services = services::current()?;
    let value = services.kv_get(read_key(key)?).await?;
    Ok(value.map(Found::from_document).transpose()?)
}

/// `value` is as `json.luau` flattens it.
async fn put(key: &[u8], value: Vec<&[u8]>) -> Result<(), Failure> {
    let services = services::current()?;
    let key = read_key(key)?;
    let (value, _room) = document(&value, LARGEST_VALUE)?;
    Ok(services.kv_put(key, value).await?)
}

/// Whether it was there.
async fn delete(key: &[u8]) -> Result<bool, Failure> {
    let services = services::current()?;
    Ok(services.kv_delete(read_key(key)?).await?)
}

async fn registry_put(key: &[u8], value: Vec<&[u8]>) -> Result<(), Failure> {
    let services = services::current()?;
    let key = read_key(key)?;
    let (value, _room) = document(&value, LARGEST_REGISTRY_ENTRY)?;
    Ok(services.registry_put(key, value).await?)
}

/// A list of objects with `key` and `value`. The store has a limit of its own, whatever this one is.
async fn registry_list(limit: u32) -> Result<Found, Failure> {
    let services = services::current()?;
    let entries = services.registry_list(limit as usize).await?.into_iter();
    let entries = entries.map(|(key, value)| {
        let fields = [("key", Value::String(key)), ("value", value)];
        let fields = fields.map(|(name, field)| (name.to_owned(), field));
        Value::Object(Map::from_iter(fields))
    });
    Ok(Found::from_document(entries.collect())?)
}

fn read_key(key: &[u8]) -> Result<&str, Failure> {
    let key = str::from_utf8(key).map_err(|_| TextError("a key must be UTF-8".to_owned()))?;
    check_key(key)?;
    Ok(key)
}

/// Keep the room for as long as the value.
fn document(tokens: &[&[u8]], most: usize) -> Result<(Value, json::Room), Failure> {
    if least_bytes(tokens) > most {
        return Err(KvError::TooLarge(most).into());
    }
    Ok(json::document(tokens)?)
}

/// The JSON of these tokens has no fewer. A text or name has two quotes in place of the byte for its kind, and what is escaped only gets longer. A number can
/// be written in a shorter way than the script has.
fn least_bytes(tokens: &[&[u8]]) -> usize {
    let bytes = tokens.iter().map(|token| match token.first() {
        Some(b'n') => 1,
        _ => token.len(),
    });
    bytes.sum()
}

/// With a code, so that `registry.luau` can tell it from the end of a request. No script sees the code.
#[derive(Debug)]
struct Failure {
    code: &'static str,
    message: String,
}

impl From<KvError> for Failure {
    fn from(error: KvError) -> Self {
        Self {
            code: "kv",
            message: error.to_string(),
        }
    }
}

impl From<TextError> for Failure {
    fn from(TextError(message): TextError) -> Self {
        Self {
            code: "encode",
            message,
        }
    }
}

impl Display for Failure {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl ErrorCode for Failure {
    fn code(&self) -> &str {
        self.code
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, sync::Arc};

    use serde_json::json;
    use tokio::runtime::{Builder, Runtime};

    use crate::{
        app::{App, AppFiles, MAIN, Name},
        kv_store::KvStore,
        manifest,
        services::Services,
    };

    use super::*;

    const KV: &str = r#"{ "apis": ["neocloud:kv"] }"#;
    const DESKTOP: &str = r#"{
        "app": "apps",
        "resources": { "kv": { "registry": { "share": "*" } } },
        "resource_allowlist": ["kv://apps/registry"]
    }"#;

    /// As in a VM of this app, whose thread has a runtime of its own.
    fn run_in<R>(name: &str, manifest: &str, calls: impl Future<Output = R>) -> R {
        let files = [(MAIN, ""), (manifest::FILE, manifest)];
        let files = files.map(|(path, content)| (path.to_owned(), content.as_bytes().to_vec()));
        let files = AppFiles::from(BTreeMap::from(files));
        let app = App::new(Name::new(name).unwrap(), files).unwrap();
        let server = Runtime::new().unwrap();
        let services = {
            let _entered = server.enter();
            Arc::new(Services::new(&app, Arc::new(KvStore::in_memory())))
        };
        services::connect(services, || {
            let runtime = Builder::new_current_thread().build().unwrap();
            runtime.block_on(calls)
        })
    }

    fn tokens<const COUNT: usize>(tokens: [&'static [u8]; COUNT]) -> Vec<&'static [u8]> {
        tokens.into()
    }

    fn problem<T>(result: Result<T, Failure>) -> String {
        result.err().map(|error| error.message).unwrap_or_default()
    }

    #[test]
    fn a_value_goes_there_and_back() {
        run_in("shop", KV, async {
            assert!(get(b"a").await.unwrap().is_none());
            let value = tokens([b"{", b"kb", b"[", b"n1", b"z", b"spear", b"]", b"}"]);
            put(b"a", value).await.unwrap();
            assert!(get(b"a").await.unwrap().is_some());
            let kept = services::current().unwrap().kv_get("a").await;
            assert_eq!(kept, Ok(Some(json!({ "b": [1, null, "pear"] }))));
            assert!(delete(b"a").await.unwrap());
            assert!(!delete(b"a").await.unwrap());
        });
    }

    #[test]
    fn a_wrong_key_is_refused() {
        run_in("shop", KV, async {
            for key in [&b""[..], b"a\0", &[b'a'; 513]] {
                assert!(problem(get(key).await).contains("1 to 512 bytes"));
                assert!(problem(put(key, tokens([b"t"])).await).contains("1 to 512 bytes"));
                assert!(problem(delete(key).await).contains("1 to 512 bytes"));
            }
            assert_eq!(problem(get(b"\xff").await), "a key must be UTF-8");
        });
    }

    #[test]
    fn the_registry_is_apart_from_the_values_of_the_app() {
        run_in("apps", DESKTOP, async {
            registry_put(b"apps", tokens([b"t"])).await.unwrap();
            registry_list(1000).await.unwrap();
            let other = registry_put(b"notes", tokens([b"t"])).await;
            assert!(problem(other).contains("under its own name"));
            assert!(problem(get(b"apps").await).contains("has to ask for this"));
        });
        run_in("shop", KV, async {
            assert!(problem(registry_list(1).await).contains("has to ask for this"));
            let put = registry_put(b"shop", tokens([b"t"])).await;
            assert!(problem(put).contains("has to ask for this"));
        });
    }

    #[test]
    fn without_services_each_call_is_an_error() {
        let runtime = Builder::new_current_thread().build().unwrap();
        let error = runtime.block_on(get(b"a"));
        assert!(problem(error).contains("has to ask for this"));
    }

    /// If the store takes more or less one day, this says so.
    #[test]
    fn the_limits_are_those_of_the_store() {
        run_in("shop", KV, async {
            let text = |bytes| format!("s{}", "a".repeat(bytes));
            let [most, more] = [LARGEST_VALUE - 2, LARGEST_VALUE - 1].map(text);
            put(b"a", vec![most.as_bytes()]).await.unwrap();
            let refused = problem(put(b"a", vec![more.as_bytes()]).await);
            assert!(refused.contains("262144 bytes"), "{refused}");
            let services = services::current().unwrap();
            let of_store = services.kv_put("a", json!(more[1..])).await;
            assert_eq!(of_store, Err(KvError::TooLarge(LARGEST_VALUE)));
        });
        run_in("apps", DESKTOP, async {
            let text = |bytes| format!("s{}", "a".repeat(bytes));
            let [most, more] = [LARGEST_REGISTRY_ENTRY - 2, LARGEST_REGISTRY_ENTRY - 1].map(text);
            registry_put(b"apps", vec![most.as_bytes()]).await.unwrap();
            let refused = problem(registry_put(b"apps", vec![more.as_bytes()]).await);
            assert!(refused.contains("8192 bytes"), "{refused}");
            let services = services::current().unwrap();
            let of_store = services.registry_put("apps", json!(more[1..])).await;
            assert_eq!(of_store, Err(KvError::TooLarge(LARGEST_REGISTRY_ENTRY)));
        });
    }

    #[test]
    fn nothing_that_fits_is_refused_early() {
        let tokens: [&[u8]; 14] = [
            b"[",
            b"{",
            b"k",
            b"s",
            b"kname",
            b"s\"\n",
            b"}",
            b"n1.00000000000000000000",
            b"n-1e+100",
            b"z",
            b"t",
            b"f",
            b"s",
            b"]",
        ];
        let (value, _room) = document(&tokens, LARGEST_VALUE).unwrap();
        assert!(least_bytes(&tokens) <= value.to_string().len());
    }

    /// Before it takes any room: this would be more than all JSON of a VM may have.
    #[test]
    fn a_value_with_too_many_parts_is_refused_early() {
        let tokens = vec![&b"z"[..]; 2 << 20];
        let refused = document(&tokens, LARGEST_VALUE).err().unwrap();
        assert!(refused.message.contains("262144 bytes"), "{refused}");
    }
}
