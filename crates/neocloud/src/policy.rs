//! What an operator has decided for one app: which of the capabilities that it requests it gets, and its settings and secrets.
//!
//! A [`Policy`] belongs to the app and not to one of its versions, so that neither an upgrade nor a rollback changes it. It does no I/O. All that it says
//! about itself, in `Debug`, in a [`Report`] or in a [`PolicyError`], is without the values of settings and secrets.

use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fmt,
};

use crypto_secretbox::{Key, KeyInit, Nonce, Tag, XSalsa20Poly1305, aead::AeadInPlace};
use serde_json::{Map, Value, json};

use crate::{
    app::{App, Name},
    manifest::{self, LONGEST_VAR, MOST_VARS},
};

/// Has the [`SecretKey`]. A server without secrets does not need it.
pub const SECRET_KEY_VARIABLE: &str = "NEOCLOUD_SECRET_KEY";

/// The module that gives an app its settings. Without it, the app gets none.
const ENV: Capability = Capability::Module("@neocloud/env");

/// Something that an app can request and an operator can grant. There is none for native code.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Capability {
    /// By the name that [`manifest::offered`] gives.
    Module(&'static str),
    /// [`manifest::REGISTRY`]. `@neocloud/kv` does not include it.
    Registry,
    /// To run without a manifest, as a program for Lute's server. It includes no other one, and no other one includes it.
    Legacy,
}

impl Capability {
    const LEGACY: &str = "legacy";

    /// Reads what `Display` writes.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            manifest::REGISTRY => Some(Self::Registry),
            Self::LEGACY => Some(Self::Legacy),
            module => manifest::offered(module).map(Self::Module),
        }
    }

    /// Exactly what this version of an app asks for.
    pub fn requested_by(app: &App) -> BTreeSet<Self> {
        let Some(manifest) = &app.manifest else {
            return BTreeSet::from([Self::Legacy]);
        };
        let registry = manifest.grants_registry(&app.name);
        let registry = registry.then_some(Self::Registry);
        manifest
            .modules()
            .map(Self::Module)
            .chain(registry)
            .collect()
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Module(name) => name,
            Self::Registry => manifest::REGISTRY,
            Self::Legacy => Self::LEGACY,
        })
    }
}

/// What can grant something by itself. Nothing else can: an upgrade, a rollback, a restart and a version from a public feed only get to [`Policy::prepare`].
#[derive(Clone, Copy, Debug)]
pub enum Change {
    /// An operator deploys an app that has no version yet.
    FirstManual,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingKind {
    Plain,
    Secret,
}

#[derive(Clone)]
enum Setting {
    Plain(String),
    Secret(Sealed),
}

/// For operators and developers.
#[derive(Debug, Eq, PartialEq)]
pub struct Report {
    pub requested: BTreeSet<Capability>,
    /// Requested but not granted.
    pub unmet: BTreeSet<Capability>,
    /// Granted but not requested by this version, which does not get them.
    pub unused: BTreeSet<Capability>,
    /// What the operator has set, by name.
    pub settings: BTreeMap<String, SettingKind>,
    /// Whether the app runs without the latest changes. They take effect when it starts next.
    pub is_pending: bool,
}

/// Of one app. It goes when the app is removed.
#[derive(Clone)]
pub struct Policy {
    app: Name,
    /// Counts the changes.
    revision: u64,
    /// `None` until something was granted or withdrawn.
    grants: Option<BTreeSet<Capability>>,
    settings: BTreeMap<String, Setting>,
    /// See [`Self::stamp`].
    stamp: Option<i64>,
}

impl Policy {
    /// For an app that has none. It grants nothing yet.
    pub fn new(app: Name) -> Self {
        Self {
            app,
            revision: 0,
            grants: None,
            settings: BTreeMap::new(),
            stamp: None,
        }
    }

    /// Which write of the store this comes from, or `None` if the store had no policy. The store gives each write another one and never the same again, unlike
    /// the revision, which starts anew with an app that is removed and deployed again. Changes of this policy leave it, and it is not in the record.
    pub fn stamp(&self) -> Option<i64> {
        self.stamp
    }

    /// For the store alone, once it has read or kept this.
    pub fn set_stamp(&mut self, stamp: i64) {
        self.stamp = Some(stamp);
    }

    /// An app that has started has the policy as of then. Its revision goes into [`Self::report`].
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_granted(&self, capability: Capability) -> bool {
        let grants = self.grants.as_ref();
        grants.is_some_and(|grants| grants.contains(&capability))
    }

    /// Grants all that the first version of an app requests, unless an operator has decided before. Then this only checks the grants, and an error changes
    /// nothing. The caller keeps the grants together with the version or not at all.
    pub fn admit(&mut self, app: &App, Change::FirstManual: Change) -> Result<(), PolicyError> {
        let requested = self.requested_by(app)?;
        if self.grants.is_none() {
            self.decide(requested);
            return Ok(());
        }
        self.check(&requested)
    }

    /// Makes an app ready for one start: checks its grants, and puts the operator's values in front of the variables of its manifest. They only get there if
    /// the app has `@neocloud/env`, and then the server shows no message of the app. `key` is only needed if there are secrets. An error changes nothing.
    ///
    /// This changes only what is in memory, and not the files. `app` must be new from its files or a clone of such a one, or it keeps values from before.
    pub fn prepare(&self, app: &mut App, key: Option<&SecretKey>) -> Result<(), PolicyError> {
        let requested = self.requested_by(app)?;
        self.check(&requested)?;
        let Some(manifest) = app.manifest.as_mut() else {
            return Ok(());
        };
        if self.settings.is_empty() || !requested.contains(&ENV) {
            return Ok(());
        }
        let mut values = BTreeMap::new();
        for (name, setting) in &self.settings {
            let value = match setting {
                Setting::Plain(value) => value.clone(),
                Setting::Secret(sealed) => {
                    let key = key.ok_or(PolicyError::NoSecretKey)?;
                    let value = key.open(&self.app, name, sealed);
                    value.ok_or_else(|| PolicyError::CannotOpen(name.clone()))?
                }
            };
            values.insert(name.clone(), value);
        }
        manifest.vars.extend(values);
        manifest.hides_messages = true;
        Ok(())
    }

    /// Grants exactly these, which an operator has named, beside those from before. No version has to request them yet, so that an operator can do this before
    /// an upgrade that needs more. A version only ever gets what it requests.
    pub fn approve(&mut self, capabilities: &BTreeSet<Capability>) {
        let mut grants = self.grants.clone().unwrap_or_default();
        grants.extend(capabilities);
        self.decide(grants);
    }

    pub fn withdraw(&mut self, capabilities: &BTreeSet<Capability>) {
        let mut grants = self.grants.clone().unwrap_or_default();
        grants.retain(|capability| !capabilities.contains(capability));
        self.decide(grants);
    }

    /// Also replaces the value. A secret stays one until it is removed.
    pub fn set_plain(&mut self, name: &str, value: &str) -> Result<(), PolicyError> {
        self.check_setting(name, value)?;
        match self.settings.get(name) {
            Some(Setting::Secret(_)) => return Err(PolicyError::IsSecret(name.to_owned())),
            Some(Setting::Plain(old)) if old == value => return Ok(()),
            _ => {}
        }
        self.put(name, Setting::Plain(value.to_owned()));
        Ok(())
    }

    /// Also rotates it, and makes a plain setting a secret.
    pub fn set_secret(
        &mut self,
        name: &str,
        value: &str,
        key: Option<&SecretKey>,
    ) -> Result<(), PolicyError> {
        self.check_setting(name, value)?;
        let key = key.ok_or(PolicyError::NoSecretKey)?;
        let sealed = key.seal(&self.app, name, value)?;
        self.put(name, Setting::Secret(sealed));
        Ok(())
    }

    /// A setting or a secret. The app then has what its manifest says, if that has the name.
    pub fn remove_setting(&mut self, name: &str) -> Result<(), PolicyError> {
        if !manifest::is_var_name(name) {
            return Err(PolicyError::InvalidName);
        }
        if self.settings.remove(name).is_none() {
            return Err(PolicyError::NoSetting(name.to_owned()));
        }
        self.revision += 1;
        Ok(())
    }

    /// `running` is the [`Self::revision`] that the app has started with, if it runs.
    pub fn report(&self, app: &App, running: Option<u64>) -> Result<Report, PolicyError> {
        let requested = self.requested_by(app)?;
        let grants = self.grants.iter().flatten().copied();
        Ok(Report {
            unmet: self.unmet(&requested),
            unused: grants.filter(|grant| !requested.contains(grant)).collect(),
            settings: self.settings(),
            is_pending: running.is_some_and(|revision| revision != self.revision),
            requested,
        })
    }

    /// For the store alone: plain settings are readable in it. Secrets are not.
    pub fn to_record(&self) -> String {
        let names = |grants: &BTreeSet<Capability>| {
            let names = grants.iter().map(Capability::to_string);
            names.collect::<Vec<_>>()
        };
        let settings = self.settings.iter().map(|(name, setting)| {
            let setting = match setting {
                Setting::Plain(value) => json!({ "plain": value }),
                Setting::Secret(sealed) => json!({ "sealed": to_hex(&sealed.0) }),
            };
            (name.clone(), setting)
        });
        let record = json!({
            "app": self.app.to_string(),
            "revision": self.revision,
            "grants": self.grants.as_ref().map(names),
            "settings": settings.collect::<Map<_, _>>(),
        });
        record.to_string()
    }

    /// Reads what [`Self::to_record`] has written for this app. Anything unclear is an error, so that no decision gets lost.
    pub fn from_record(app: Name, record: &str) -> Result<Self, PolicyError> {
        Self::read_record(app, record).ok_or(PolicyError::InvalidRecord)
    }

    fn read_record(app: Name, record: &str) -> Option<Self> {
        let record = serde_json::from_str::<Value>(record).ok()?;
        if record.get("app")?.as_str()? != app.to_string() {
            return None;
        }
        let grants = match record.get("grants")? {
            Value::Null => None,
            grants => {
                let grants = grants.as_array()?.iter();
                let grants = grants.map(|grant| Capability::parse(grant.as_str()?));
                Some(grants.collect::<Option<_>>()?)
            }
        };
        let settings = record.get("settings")?.as_object()?.iter();
        let settings = settings.map(|(name, setting)| {
            let fields = setting.as_object().filter(|fields| fields.len() == 1)?;
            let (kind, value) = fields.iter().next()?;
            let value = value.as_str()?;
            let setting = match kind.as_str() {
                "plain" => Setting::Plain(value.to_owned()),
                "sealed" => Setting::Secret(Sealed(from_hex(value)?)),
                _ => return None,
            };
            manifest::is_var_name(name).then(|| (name.clone(), setting))
        });
        Some(Self {
            app,
            revision: record.get("revision")?.as_u64()?,
            grants,
            settings: settings.collect::<Option<_>>()?,
            stamp: None,
        })
    }

    /// Fails for another app, so that no mistake of a caller gives it what this one has.
    fn requested_by(&self, app: &App) -> Result<BTreeSet<Capability>, PolicyError> {
        if app.name != self.app {
            return Err(PolicyError::OtherApp);
        }
        Ok(Capability::requested_by(app))
    }

    fn check(&self, requested: &BTreeSet<Capability>) -> Result<(), PolicyError> {
        let unmet = self.unmet(requested);
        if unmet.is_empty() {
            Ok(())
        } else {
            Err(PolicyError::NotGranted(unmet))
        }
    }

    fn unmet(&self, requested: &BTreeSet<Capability>) -> BTreeSet<Capability> {
        let requested = requested.iter().copied();
        requested
            .filter(|&capability| !self.is_granted(capability))
            .collect()
    }

    fn decide(&mut self, grants: BTreeSet<Capability>) {
        let grants = Some(grants);
        if self.grants != grants {
            self.grants = grants;
            self.revision += 1;
        }
    }

    fn check_setting(&self, name: &str, value: &str) -> Result<(), PolicyError> {
        if !manifest::is_var_name(name) {
            return Err(PolicyError::InvalidName);
        }
        if value.len() > LONGEST_VAR {
            return Err(PolicyError::TooLong(name.to_owned()));
        }
        if !self.settings.contains_key(name) && self.settings.len() >= MOST_VARS {
            return Err(PolicyError::TooMany);
        }
        Ok(())
    }

    fn put(&mut self, name: &str, setting: Setting) {
        self.settings.insert(name.to_owned(), setting);
        self.revision += 1;
    }

    fn settings(&self) -> BTreeMap<String, SettingKind> {
        let settings = self.settings.iter().map(|(name, setting)| {
            let kind = match setting {
                Setting::Plain(_) => SettingKind::Plain,
                Setting::Secret(_) => SettingKind::Secret,
            };
            (name.clone(), kind)
        });
        settings.collect()
    }
}

impl fmt::Debug for Policy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Policy")
            .field("app", &self.app)
            .field("revision", &self.revision)
            .field("grants", &self.grants)
            .field("settings", &self.settings())
            .finish()
    }
}

const KEY_SIZE: usize = XSalsa20Poly1305::KEY_SIZE;
const NONCE_SIZE: usize = XSalsa20Poly1305::NONCE_SIZE;
const TAG_SIZE: usize = XSalsa20Poly1305::TAG_SIZE;

/// A nonce, a tag and an encrypted message, which starts with what [`context`] gives.
#[derive(Clone)]
struct Sealed(Vec<u8>);

/// The key of the operator for the secrets of all apps.
pub struct SecretKey(Key);

impl SecretKey {
    /// `text` is the value of [`SECRET_KEY_VARIABLE`]. It must not be the token of the API, which more people and programs have.
    pub fn parse(text: &str, api_token: &str) -> Result<Self, PolicyError> {
        if text.eq_ignore_ascii_case(api_token) {
            return Err(PolicyError::KeyIsToken);
        }
        let key = from_hex(text).ok_or(PolicyError::InvalidKey)?;
        let key = <[u8; KEY_SIZE]>::try_from(key).map_err(|_| PolicyError::InvalidKey)?;
        Ok(Self(Key::from(key)))
    }

    fn seal(&self, app: &Name, name: &str, value: &str) -> Result<Sealed, PolicyError> {
        let mut nonce = [0; NONCE_SIZE];
        getrandom::fill(&mut nonce).map_err(|_| PolicyError::CannotSeal)?;
        let context = context(app, name);
        let mut sealed = [
            &nonce[..],
            &[0; TAG_SIZE][..],
            context.as_bytes(),
            value.as_bytes(),
        ]
        .concat();
        let (head, message) = sealed.split_at_mut(NONCE_SIZE + TAG_SIZE);
        let cipher = XSalsa20Poly1305::new(&self.0);
        let tag = cipher.encrypt_in_place_detached(&Nonce::from(nonce), b"", message);
        let tag = tag.map_err(|_| PolicyError::CannotSeal)?;
        head[NONCE_SIZE..].copy_from_slice(&tag);
        Ok(Sealed(sealed))
    }

    /// `None` if it was sealed with another key, for another app or under another name, or if it was changed.
    fn open(&self, app: &Name, name: &str, sealed: &Sealed) -> Option<String> {
        let (nonce, rest) = sealed.0.split_first_chunk::<NONCE_SIZE>()?;
        let (tag, message) = rest.split_first_chunk::<TAG_SIZE>()?;
        let mut message = message.to_vec();
        let (nonce, tag) = (Nonce::from(*nonce), Tag::from(*tag));
        let cipher = XSalsa20Poly1305::new(&self.0);
        cipher
            .decrypt_in_place_detached(&nonce, b"", &mut message, &tag)
            .ok()?;
        let value = message.strip_prefix(context(app, name).as_bytes())?;
        String::from_utf8(value.to_vec()).ok()
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretKey(…)")
    }
}

/// Binds a secret to its place, because a secret box has no other data that it proves. Neither name can have a `\0`.
fn context(app: &Name, name: &str) -> String {
    format!("neocloud-secret-1\0{app}\0{name}\0")
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let bytes = pairs
        .iter()
        .map(|&[high, low]| u8::try_from(digit(high)? * 16 + digit(low)?).ok());
    bytes.collect()
}

/// None has a value in it. A name is only there if it is a valid one, because people mix up names and values.
#[derive(Debug, Eq, PartialEq)]
pub enum PolicyError {
    NotGranted(BTreeSet<Capability>),
    OtherApp,
    InvalidName,
    TooLong(String),
    TooMany,
    IsSecret(String),
    NoSetting(String),
    NoSecretKey,
    InvalidKey,
    KeyIsToken,
    CannotSeal,
    CannotOpen(String),
    InvalidRecord,
}

impl fmt::Display for PolicyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotGranted(unmet) => {
                let unmet = unmet.iter().map(|capability| format!("`{capability}`"));
                let unmet = unmet.collect::<Vec<_>>().join(", ");
                write!(formatter, "the app needs a grant for {unmet}")
            }
            Self::OtherApp => formatter.write_str("the policy is for another app"),
            Self::InvalidName => formatter.write_str(
                "the name of a setting takes up to 64 English letters, digits and `_`, and no digit first",
            ),
            Self::TooLong(name) => write!(formatter, "`{name}` may have {LONGEST_VAR} bytes"),
            Self::TooMany => write!(formatter, "an app may have {MOST_VARS} settings and secrets"),
            Self::IsSecret(name) => write!(
                formatter,
                "`{name}` is a secret: remove it before it becomes a plain setting"
            ),
            Self::NoSetting(name) => write!(formatter, "there is no setting `{name}`"),
            Self::NoSecretKey => write!(formatter, "secrets need {SECRET_KEY_VARIABLE}"),
            Self::InvalidKey => write!(
                formatter,
                "{SECRET_KEY_VARIABLE} must have 64 hexadecimal digits"
            ),
            Self::KeyIsToken => write!(
                formatter,
                "{SECRET_KEY_VARIABLE} must not be the token of the API"
            ),
            Self::CannotSeal => formatter.write_str("the secret cannot be encrypted"),
            Self::CannotOpen(name) => write!(
                formatter,
                "the secret `{name}` cannot be decrypted: {SECRET_KEY_VARIABLE} is another one, or the secret was changed"
            ),
            Self::InvalidRecord => formatter.write_str("the stored policy cannot be read"),
        }
    }
}

impl Error for PolicyError {}

#[cfg(test)]
mod tests {
    use crate::app::{AppFiles, MAIN};

    use super::*;

    const ENV_ONLY: &str = r#"{ "apis": ["neocloud:env"], "vars": { "MODE": "default" } }"#;
    const ENV_AND_HTTP: &str = r#"{ "apis": ["neocloud:env", "@neocloud/http"] }"#;
    const HTTP: Capability = Capability::Module("@neocloud/http");
    const KV: Capability = Capability::Module("@neocloud/kv");

    fn name(name: &str) -> Name {
        Name::new(name).unwrap()
    }

    fn app(of: &str, manifest: Option<&str>) -> App {
        let mut files = BTreeMap::from([(MAIN.to_owned(), Vec::new())]);
        if let Some(manifest) = manifest {
            files.insert(manifest::FILE.to_owned(), manifest.into());
        }
        App::new(name(of), AppFiles::from(files)).unwrap()
    }

    fn deployed(app: &App) -> Policy {
        let mut policy = Policy::new(app.name.clone());
        policy.admit(app, Change::FirstManual).unwrap();
        policy
    }

    fn key(digit: &str) -> SecretKey {
        SecretKey::parse(&digit.repeat(64), "token").unwrap()
    }

    /// What `@neocloud/env` reads once the app is prepared.
    fn vars(
        policy: &Policy,
        app: &App,
        key: Option<&SecretKey>,
    ) -> Result<BTreeMap<String, String>, PolicyError> {
        let mut app = app.clone();
        policy.prepare(&mut app, key)?;
        Ok(app
            .manifest
            .map(|manifest| manifest.vars)
            .unwrap_or_default())
    }

    /// As for an upgrade, a rollback or a restart.
    fn start(policy: &Policy, app: &App) -> Result<(), PolicyError> {
        policy.prepare(&mut app.clone(), None)
    }

    fn not_granted<const COUNT: usize>(unmet: [Capability; COUNT]) -> Result<(), PolicyError> {
        Err(PolicyError::NotGranted(unmet.into()))
    }

    #[test]
    fn requests_are_exact_and_canonical() {
        let both = r#"{
            "apis": ["neocloud:kv", "@neocloud/kv"],
            "resource_allowlist": ["kv://apps/registry"]
        }"#;
        for (of, manifest, expected) in [
            ("shop", None, vec![Capability::Legacy]),
            ("shop", Some("{}"), vec![]),
            ("shop", Some(r#"{ "apis": ["neocloud:kv"] }"#), vec![KV]),
            ("shop", Some(both), vec![KV, Capability::Registry]),
            // It does not say that it is the owner.
            ("apps", Some(both), vec![KV]),
        ] {
            let requested = Capability::requested_by(&app(of, manifest));
            assert_eq!(requested, expected.into_iter().collect(), "{manifest:?}");
        }
    }

    #[test]
    fn a_capability_has_one_spelling() {
        for capability in [HTTP, KV, Capability::Registry, Capability::Legacy] {
            let text = capability.to_string();
            assert_eq!(Capability::parse(&text), Some(capability), "{text}");
        }
        for text in ["", "neocloud:http", "@neoc/json", "@sqlx/pool", "native"] {
            assert_eq!(Capability::parse(text), None, "{text}");
        }
    }

    #[test]
    fn only_the_first_manual_deployment_grants_by_itself() {
        let first = app("shop", Some(ENV_AND_HTTP));
        let refused = start(&Policy::new(name("shop")), &first);
        assert_eq!(refused, not_granted([ENV, HTTP]));
        let granted = deployed(&first).grants;
        assert_eq!(granted, Some(BTreeSet::from([ENV, HTTP])));

        // Settings are no decision about grants, but a withdrawal is.
        let mut policy = Policy::new(name("shop"));
        policy.set_plain("MODE", "a").unwrap();
        policy.clone().admit(&first, Change::FirstManual).unwrap();
        policy.withdraw(&BTreeSet::from([HTTP]));
        let refused = policy.admit(&first, Change::FirstManual);
        assert_eq!(refused, not_granted([ENV, HTTP]));
    }

    #[test]
    fn a_change_of_version_needs_a_grant_for_what_is_new() {
        let old = app("shop", Some(ENV_ONLY));
        let new = app("shop", Some(ENV_AND_HTTP));
        let mut policy = deployed(&old);
        let again = policy.admit(&new, Change::FirstManual);
        assert_eq!(again, not_granted([HTTP]));
        assert_eq!(start(&policy, &new), not_granted([HTTP]));

        // Another one is no help.
        policy.approve(&BTreeSet::from([KV]));
        assert_eq!(start(&policy, &new), not_granted([HTTP]));
        policy.approve(&BTreeSet::from([HTTP]));
        start(&policy, &new).unwrap();
        start(&policy, &old).unwrap();
        let unused = policy.report(&old, None).unwrap().unused;
        assert_eq!(unused, BTreeSet::from([HTTP, KV]));

        let before = policy.revision();
        policy.approve(&BTreeSet::from([HTTP]));
        assert_eq!(policy.revision(), before);
    }

    #[test]
    fn an_approval_before_the_first_version_grants_only_what_it_names() {
        let mut policy = Policy::new(name("shop"));
        policy.approve(&BTreeSet::from([HTTP]));
        let first = app("shop", Some(ENV_AND_HTTP));
        let refused = policy.admit(&first, Change::FirstManual);
        assert_eq!(refused, not_granted([ENV]));
    }

    #[test]
    fn no_app_starts_again_without_what_was_withdrawn() {
        let shop = app("shop", Some(ENV_AND_HTTP));
        let mut policy = deployed(&shop);
        policy.withdraw(&BTreeSet::from([HTTP]));
        assert_eq!(start(&policy, &shop), not_granted([HTTP]));
    }

    #[test]
    fn an_app_cannot_drop_its_manifest_to_get_more() {
        let with = app("shop", Some(ENV_ONLY));
        let without = app("shop", None);
        let refused = not_granted([Capability::Legacy]);
        assert_eq!(start(&deployed(&with), &without), refused);

        let mut policy = deployed(&without);
        start(&policy, &without).unwrap();
        assert_eq!(start(&policy, &with), not_granted([ENV]));
        policy.withdraw(&BTreeSet::from([Capability::Legacy]));
        assert_eq!(start(&policy, &without), refused);
    }

    #[test]
    fn the_registry_is_apart_from_keys_and_values() {
        let kv = app("shop", Some(r#"{ "apis": ["neocloud:kv"] }"#));
        let registry = r#"{ "resource_allowlist": ["kv://apps/registry"] }"#;
        let registry = app("shop", Some(registry));
        let mut policy = deployed(&kv);
        let refused = start(&policy, &registry);
        assert_eq!(refused, not_granted([Capability::Registry]));
        policy.approve(&BTreeSet::from([Capability::Registry]));
        start(&policy, &registry).unwrap();
    }

    #[test]
    fn apps_with_the_same_names_stay_apart_after_a_restart_and_a_rollback() {
        let key = key("a");
        let records = ["shop", "notes"].map(|of| {
            let mut policy = deployed(&app(of, Some(ENV_ONLY)));
            policy.set_plain("MODE", &format!("mode of {of}")).unwrap();
            let secret = format!("secret of {of}");
            policy.set_secret("TOKEN", &secret, Some(&key)).unwrap();
            (of, policy.to_record())
        });
        for (of, record) in &records {
            assert!(!record.contains("secret of"));
            let policy = Policy::from_record(name(of), record).unwrap();
            assert_eq!(policy.to_record(), *record);
            // The live version again, and then an earlier one.
            for manifest in [ENV_ONLY, r#"{ "apis": ["neocloud:env"] }"#] {
                let version = app(of, Some(manifest));
                let vars = vars(&policy, &version, Some(&key)).unwrap();
                assert_eq!(vars["MODE"], format!("mode of {of}"));
                assert_eq!(vars["TOKEN"], format!("secret of {of}"));
            }
        }
        let wrong = Policy::from_record(name("notes"), &records[0].1);
        assert_eq!(wrong.unwrap_err(), PolicyError::InvalidRecord);
        let shop = Policy::from_record(name("shop"), &records[0].1).unwrap();
        let other = vars(&shop, &app("notes", Some(ENV_ONLY)), Some(&key));
        assert_eq!(other.unwrap_err(), PolicyError::OtherApp);
    }

    #[test]
    fn settings_come_before_the_manifest_and_only_with_env() {
        let shop = app("shop", Some(ENV_ONLY));
        let mut policy = deployed(&shop);
        let mode = |policy: &Policy| vars(policy, &shop, None).unwrap()["MODE"].clone();
        assert_eq!(mode(&policy), "default");
        policy.set_plain("MODE", "fast").unwrap();
        assert_eq!(mode(&policy), "fast");
        policy.remove_setting("MODE").unwrap();
        assert_eq!(mode(&policy), "default");
        let gone = policy.remove_setting("MODE");
        assert_eq!(gone, Err(PolicyError::NoSetting("MODE".to_owned())));

        // Without the module there is no value, and so nothing to hide.
        let http = r#"{ "apis": ["neocloud:http"], "vars": { "MODE": "default" } }"#;
        for (manifest, is_hidden) in [(Some(ENV_ONLY), true), (Some(http), false), (None, false)] {
            let mut shop = app("shop", manifest);
            let mut policy = deployed(&shop);
            policy.prepare(&mut shop, None).unwrap();
            assert!(!shop.hides_messages(), "{manifest:?}");
            policy.set_plain("MODE", "fast").unwrap();
            policy.prepare(&mut shop, None).unwrap();
            assert_eq!(shop.hides_messages(), is_hidden, "{manifest:?}");
            let mode = shop.manifest.map(|manifest| manifest.vars["MODE"].clone());
            assert_eq!(mode.as_deref() == Some("fast"), is_hidden);
        }
    }

    #[test]
    fn a_secret_can_be_rotated_and_only_removed_to_be_plain() {
        let (shop, key) = (app("shop", Some(ENV_ONLY)), key("a"));
        let mut policy = deployed(&shop);
        policy.set_plain("TOKEN", "plain").unwrap();
        for value in ["first", "second", "second"] {
            let before = policy.to_record();
            policy.set_secret("TOKEN", value, Some(&key)).unwrap();
            // The nonce is always another one.
            assert_ne!(policy.to_record(), before);
            let vars = vars(&policy, &shop, Some(&key)).unwrap();
            assert_eq!(vars["TOKEN"], value);
        }
        let plain = policy.set_plain("TOKEN", "plain");
        assert_eq!(plain, Err(PolicyError::IsSecret("TOKEN".to_owned())));
        policy.remove_setting("TOKEN").unwrap();
        policy.set_plain("TOKEN", "plain").unwrap();
    }

    #[test]
    fn a_secret_opens_only_in_its_place_and_with_its_key() {
        let (right, shop) = (key("a"), name("shop"));
        let sealed = right.seal(&shop, "TOKEN", "pears").unwrap();
        let opened = right.open(&shop, "TOKEN", &sealed);
        assert_eq!(opened.as_deref(), Some("pears"));
        assert_eq!(right.open(&name("notes"), "TOKEN", &sealed), None);
        assert_eq!(right.open(&shop, "OTHER", &sealed), None);
        assert_eq!(key("b").open(&shop, "TOKEN", &sealed), None);
        for index in [0, NONCE_SIZE, sealed.0.len() - 1] {
            let mut changed = sealed.clone();
            changed.0[index] ^= 1;
            assert_eq!(right.open(&shop, "TOKEN", &changed), None, "{index}");
        }
        let short = Sealed(sealed.0[..NONCE_SIZE + 1].to_vec());
        assert_eq!(right.open(&shop, "TOKEN", &short), None);
    }

    #[test]
    fn the_key_is_needed_only_for_secrets() {
        let shop = app("shop", Some(ENV_ONLY));
        let mut policy = deployed(&shop);
        policy.set_plain("MODE", "fast").unwrap();
        vars(&policy, &shop, None).unwrap();
        let refused = policy.set_secret("TOKEN", "pears", None);
        assert_eq!(refused, Err(PolicyError::NoSecretKey));
        policy
            .set_secret("TOKEN", "pears", Some(&key("a")))
            .unwrap();
        let missing = vars(&policy, &shop, None);
        assert_eq!(missing.unwrap_err(), PolicyError::NoSecretKey);
        let wrong = vars(&policy, &shop, Some(&key("b")));
        let cannot_open = PolicyError::CannotOpen("TOKEN".to_owned());
        assert_eq!(wrong.unwrap_err(), cannot_open);
    }

    #[test]
    fn a_key_has_64_digits_and_is_not_the_token() {
        let digits = "0123456789abcdefABCDEF0123456789".repeat(2);
        SecretKey::parse(&digits, "token").unwrap();
        for token in [digits.clone(), digits.to_lowercase()] {
            let error = SecretKey::parse(&digits, &token).unwrap_err();
            assert_eq!(error, PolicyError::KeyIsToken);
        }
        let signs = "+f".repeat(32);
        let umlauts = "ü".repeat(32);
        for wrong in ["", &digits[1..], &digits[2..], &signs, &umlauts] {
            let error = SecretKey::parse(wrong, "token").unwrap_err();
            assert_eq!(error, PolicyError::InvalidKey, "{wrong}");
        }
    }

    #[test]
    fn settings_have_the_limits_of_the_manifest() {
        let mut policy = Policy::new(name("shop"));
        let longest = "a".repeat(LONGEST_VAR);
        policy.set_plain("V0", &longest).unwrap();
        let long = policy.set_plain("V0", &format!("{longest}a"));
        assert_eq!(long, Err(PolicyError::TooLong("V0".to_owned())));
        for wrong in ["", "1A", "A-B", "ü", &"a".repeat(65)] {
            let invalid = Err(PolicyError::InvalidName);
            assert_eq!(policy.set_plain(wrong, ""), invalid, "{wrong}");
            assert_eq!(policy.set_secret(wrong, "", Some(&key("a"))), invalid);
            assert_eq!(policy.remove_setting(wrong), invalid);
        }
        for number in 1..MOST_VARS {
            policy.set_plain(&format!("V{number}"), "").unwrap();
        }
        assert_eq!(policy.set_plain("MORE", ""), Err(PolicyError::TooMany));
        policy.set_plain("V0", "b").unwrap();
    }

    #[test]
    fn a_report_says_what_is_missing_and_whether_a_restart_is() {
        let shop = app("shop", Some(ENV_AND_HTTP));
        let mut policy = deployed(&shop);
        let running = policy.revision();
        assert!(!policy.report(&shop, Some(running)).unwrap().is_pending);
        policy.withdraw(&BTreeSet::from([HTTP]));
        policy.set_plain("MODE", "fast").unwrap();
        policy
            .set_secret("TOKEN", "pears", Some(&key("a")))
            .unwrap();
        let expected = Report {
            requested: BTreeSet::from([ENV, HTTP]),
            unmet: BTreeSet::from([HTTP]),
            unused: BTreeSet::new(),
            settings: BTreeMap::from([
                ("MODE".to_owned(), SettingKind::Plain),
                ("TOKEN".to_owned(), SettingKind::Secret),
            ]),
            is_pending: true,
        };
        assert_eq!(policy.report(&shop, Some(running)).unwrap(), expected);

        // What changes nothing needs no restart.
        let running = policy.revision();
        policy.withdraw(&BTreeSet::from([HTTP]));
        policy.set_plain("MODE", "fast").unwrap();
        assert!(!policy.report(&shop, Some(running)).unwrap().is_pending);
        assert!(!policy.report(&shop, None).unwrap().is_pending);
    }

    #[test]
    fn values_are_in_no_diagnostics() {
        let (shop, key) = (app("shop", Some(ENV_ONLY)), key("a"));
        let mut policy = deployed(&shop);
        policy.set_plain("MODE", "plain-value").unwrap();
        policy
            .set_secret("TOKEN", "secret-value", Some(&key))
            .unwrap();
        let report = policy.report(&shop, None).unwrap();
        // As if the operator had put the value in place of the name.
        let mixed_up = policy.set_plain("secret-value", "TOKEN").unwrap_err();
        let text = format!("{policy:?} {report:?} {key:?} {mixed_up:?} {mixed_up}");
        assert!(text.contains("MODE") && text.contains("TOKEN"));
        assert!(!text.contains("-value") && !text.contains("aaaa"), "{text}");
    }

    #[test]
    fn an_unclear_record_is_refused() {
        let good = r#"{"app":"shop","revision":1,"grants":["legacy"],"settings":{}}"#;
        Policy::from_record(name("shop"), good).unwrap();
        for (part, other) in [
            (good, ""),
            (r#""shop""#, r#""notes""#),
            (r#""revision":1,"#, ""),
            (r#""grants":["legacy"],"#, ""),
            ("legacy", "@neocloud/other"),
            (r#"{}"#, r#"{"1A":{"plain":""}}"#),
            (r#"{}"#, r#"{"A":{"other":""}}"#),
            (r#"{}"#, r#"{"A":{"sealed":"0"}}"#),
            (r#"{}"#, r#"{"A":{"plain":"","sealed":""}}"#),
        ] {
            let record = good.replace(part, other);
            let error = Policy::from_record(name("shop"), &record).unwrap_err();
            assert_eq!(error, PolicyError::InvalidRecord, "{record}");
        }
    }
}
