//! What `@neocloud/env` and `@neocloud/log` call: what an app has declared about itself, and warnings that say which app they are from.
//!
//! Neither reads the environment of this process. Both know only the [`Settings`] that the host gives to [`connect`].

use std::{
    cell::RefCell,
    collections::BTreeMap,
    io::{self, Write},
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::{Duration, Instant},
};

use luau_vm::{Module, Offer, TextError};
use serde_json::{Map, Value, json};

use crate::{
    app::{Name, Version},
    library::module,
    logs::{Event, Failure, Logs},
};

/// `get(key)` gives the text of a variable that the app has declared, or `nil`.
pub const ENV: Module = module(c"@neocloud-host/env", || vec![Offer::new(c"get", get)]);

/// `warn(message, fields?)` writes one line of JSON to the log of the server.
///
/// `fields` is a list of names, each with its value behind it: `{ "status", "409", "error", problem }`. Functions of Rust cannot read a table
/// with names as keys. It looks empty to them, so the line then has a `problem` in place of the fields. `luau/neocloud/log.luau` takes such a table and
/// makes the list.
pub const LOG: Module = module(c"@neocloud-host/log", || vec![Offer::new(c"warn", warn)]);

/// All in bytes, before they are escaped.
const LONGEST_MESSAGE: usize = 1024;
const LONGEST_NAME: usize = 64;
const LONGEST_VALUE: usize = 512;
const MOST_FIELDS: usize = 16;

/// So many lines in this time, from all VMs that share the settings.
const MOST_LINES: u32 = 60;
const TIME_FOR_LINES: Duration = Duration::from_secs(60);

/// Of one app that runs. All its VMs share them, also those that start again.
pub struct Settings {
    app: Name,
    version: Option<String>,
    deployment: OnceLock<Version>,
    vars: BTreeMap<String, String>,
    hides_messages: bool,
    volume: Mutex<Volume>,
    /// Of the server, for operators.
    logs: Arc<Logs>,
    /// See [`Logs::lifetime`].
    lifetime: Arc<()>,
}

impl Settings {
    /// `version` is the one that the app declares. Scripts can read all of `vars`, so a secret of the operator needs [`Self::hide_messages`].
    pub fn new(
        app: Name,
        version: Option<String>,
        vars: BTreeMap<String, String>,
        logs: Arc<Logs>,
    ) -> Self {
        Self {
            lifetime: logs.lifetime(&app),
            app,
            version,
            deployment: OnceLock::new(),
            vars,
            hides_messages: false,
            volume: Mutex::default(),
            logs,
        }
    }

    /// If `hides`, lines have only what the host says.
    pub fn hide_messages(self, hides: bool) -> Self {
        Self {
            hides_messages: hides,
            ..self
        }
    }

    /// Tells operators what the app does, without any text of it.
    pub fn report(&self, event: Event, failure: Option<Failure>) {
        let version = self.deployment.get().copied();
        self.logs
            .report(&self.app, &self.lifetime, version, event, failure);
    }

    /// For when the app is kept, which is after its start. Until then, lines have `"pending"`. Only the first call counts.
    pub fn set_deployment(&self, version: Version) {
        let _ = self.deployment.set(version);
    }

    /// The line for a warning, or `None` if there were too many. What the app gives is apart from what the host says, so it can pass for no other app.
    fn line(&self, message: &[u8], fields: Option<&[&[u8]]>, now: Instant) -> Option<String> {
        // First, so that a line too many costs little.
        let suppressed = {
            let mut volume = self.volume.lock().unwrap_or_else(PoisonError::into_inner);
            volume.admit(now)?
        };
        let deployment = self.deployment.get();
        let deployment = deployment.map_or(json!("pending"), |version| json!(version.number()));
        if self.hides_messages {
            let mut line = json!({
                "level": "warn",
                "app": self.app.to_string(),
                "deployment": deployment,
                "hidden": true,
            });
            if suppressed > 0 {
                line["suppressed"] = json!(suppressed);
            }
            return Some(line.to_string());
        }
        let mut is_cut = false;
        let mut shorten = |text: &[u8], longest| {
            let (text, was_cut) = shorten(text, longest);
            is_cut |= was_cut;
            text
        };
        let mut line = json!({
            "level": "warn",
            "app": self.app.to_string(),
            "version": self.version.as_ref().map(|version| shorten(version.as_bytes(), LONGEST_NAME)),
            "deployment": deployment,
            "message": shorten(message, LONGEST_MESSAGE),
        });
        if let Some(fields) = fields {
            let (pairs, rest) = fields.as_chunks();
            if pairs.is_empty() || !rest.is_empty() {
                line["problem"] = json!("the fields are no list of names and values");
            } else {
                let kept = pairs.iter().take(MOST_FIELDS);
                let kept = kept.map(|[name, value]| {
                    let value = shorten(value, LONGEST_VALUE);
                    (shorten(name, LONGEST_NAME), Value::String(value))
                });
                line["fields"] = Value::Object(kept.collect::<Map<_, _>>());
                is_cut |= pairs.len() > MOST_FIELDS;
            }
        }
        if is_cut {
            line["truncated"] = json!(true);
        }
        if suppressed > 0 {
            line["suppressed"] = json!(suppressed);
        }
        Some(escape(&line.to_string()))
    }
}

/// How much an app has written lately.
#[derive(Default)]
struct Volume {
    /// When the time began that `lines` counts for.
    since: Option<Instant>,
    lines: u32,
    suppressed: u64,
}

impl Volume {
    /// How many lines were left out since the last one, or `None` if this one is to be left out too.
    fn admit(&mut self, now: Instant) -> Option<u64> {
        let is_over = |since: Instant| now.saturating_duration_since(since) >= TIME_FOR_LINES;
        if self.since.is_none_or(is_over) {
            self.since = Some(now);
            self.lines = 0;
        }
        if self.lines == MOST_LINES {
            self.suppressed = self.suppressed.saturating_add(1);
            return None;
        }
        self.lines += 1;
        Some(std::mem::take(&mut self.suppressed))
    }
}

/// The start of a text, and whether something is missing. What is not UTF-8 becomes `U+FFFD`.
fn shorten(text: &[u8], longest: usize) -> (String, bool) {
    if text.len() <= longest {
        return (String::from_utf8_lossy(text).into_owned(), false);
    }
    // Not within a character, which has up to 4 bytes.
    let mut ends = (longest - 3..=longest).rev();
    let end = ends.find(|&end| text[end] & 0xc0 != 0x80);
    let start = &text[..end.unwrap_or(longest)];
    (String::from_utf8_lossy(start).into_owned(), true)
}

/// JSON allows these in a text as they are. But they can control a terminal, or make a line look like another one.
fn escape(json: &str) -> String {
    let mut escaped = String::with_capacity(json.len());
    for character in json.chars() {
        let is_unsafe = character.is_control()
            || matches!(character, '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        if is_unsafe {
            // All of them have four digits.
            escaped.push_str(&format!("\\u{:04x}", u32::from(character)));
        } else {
            escaped.push(character);
        }
    }
    escaped
}

thread_local! {
    /// Those of the app whose VM this thread runs.
    static SETTINGS: RefCell<Option<Arc<Settings>>> = const { RefCell::new(None) };
}

/// Runs scripts whose [`ENV`] and [`LOG`] are for these settings.
pub fn connect<R>(settings: Arc<Settings>, run: impl FnOnce() -> R) -> R {
    SETTINGS.set(Some(settings));
    let result = run();
    SETTINGS.set(None);
    result
}

fn settings() -> Result<Arc<Settings>, TextError> {
    SETTINGS
        .with_borrow(Clone::clone)
        .ok_or_else(|| TextError("no app with settings runs here".to_owned()))
}

fn get(key: &str) -> Result<Option<String>, TextError> {
    Ok(settings()?.vars.get(key).cloned())
}

fn warn(message: &[u8], fields: Option<Vec<&[u8]>>) -> Result<(), TextError> {
    let settings = settings()?;
    if let Some(mut line) = settings.line(message, fields.as_deref(), Instant::now()) {
        settings.report(Event::Warned, None);
        line.push('\n');
        // In one piece, so that lines of several VMs do not mix. Goes on if nobody can read it.
        let _ = io::stderr().lock().write_all(line.as_bytes());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use luau_vm::{Everything, Files, Vm};

    use super::*;

    struct NoFiles;

    impl Files for NoFiles {
        fn locate(&self, name: &Path) -> Option<PathBuf> {
            Some(name.into())
        }

        fn name(&self, file: &Path) -> PathBuf {
            file.into()
        }

        fn real_path(&self, _: &Path) -> Option<PathBuf> {
            None
        }

        fn is_directory(&self, _: &Path) -> bool {
            false
        }

        fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
            Err(io::ErrorKind::NotFound.into())
        }

        fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
            None
        }
    }

    fn pages() -> Arc<Settings> {
        let vars = [("NAMESPACE".to_owned(), "main".to_owned())];
        let name = Name::new("pages").unwrap();
        let version = Some("1.2.0".to_owned());
        Arc::new(Settings::new(name, version, vars.into(), Arc::default()))
    }

    fn run(script: &str) -> Result<(), String> {
        const MODULES: &[Module] = &[ENV, LOG];
        let mut vm = Vm::new().unwrap();
        vm.add_require(NoFiles, MODULES, Everything).unwrap();
        let script = format!(
            "local env = require('@neocloud-host/env')
            local log = require('@neocloud-host/log')
            {script}"
        );
        vm.run(c"@test", script.as_bytes())
    }

    /// Runs the file that apps get as `@neocloud/log`, with a function in place of [`warn`] that keeps what it gets.
    #[test]
    fn the_fields_of_a_script_become_a_list() {
        thread_local! {
            static CALLS: RefCell<Vec<Vec<String>>> = const { RefCell::new(Vec::new()) };
        }
        fn keep(message: &str, fields: Option<Vec<&str>>) {
            let call = [message].into_iter().chain(fields.unwrap_or_default());
            let call = call.map(str::to_owned).collect();
            CALLS.with_borrow_mut(|calls| calls.push(call));
        }
        const MODULES: &[Module] = &[module(c"@neocloud-host/log", || {
            vec![Offer::new(c"warn", keep)]
        })];
        let mut vm = Vm::new().unwrap();
        vm.add_require(NoFiles, MODULES, Everything).unwrap();
        let script = format!(
            "local log = (function() {} end)()
            log.warn('Docker refused a request', {{ status = 409, error = 'in use' }})
            log.warn('Pages', {{ error = tostring(nil), is_new = false, gone = nil }})
            log.warn('none')
            log.warn('none', {{}})
            for _, fields in {{ 'a', 1, {{ 'a' }}, {{ a = {{}} }}, {{ a = print }}, {{ [true] = 'a' }} }} do
                assert(not pcall(log.warn, 'wrong', fields))
            end
            for _, message in {{ 1, {{}}, false }} do
                assert(not pcall(log.warn, message))
            end",
            include_str!("../luau/neocloud/log.luau")
        );
        vm.run(c"@test", script.as_bytes()).unwrap();
        let expected = [
            &[
                "Docker refused a request",
                "error",
                "in use",
                "status",
                "409",
            ][..],
            &["Pages", "error", "nil", "is_new", "false"],
            &["none"],
            &["none"],
        ];
        assert_eq!(CALLS.take(), expected);
    }

    /// The line as a reader of the log gets it.
    fn read(settings: &Settings, message: &[u8], fields: Option<&[&[u8]]>) -> Value {
        let line = settings.line(message, fields, Instant::now()).unwrap();
        assert!(!line.contains('\n'));
        serde_json::from_str(&line).unwrap()
    }

    #[test]
    fn an_app_gets_its_declared_variables_alone() {
        // Cargo sets this one for each test.
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        let script = "
            assert(env.get('NAMESPACE') == 'main')
            assert(env.get('namespace') == nil and env.get('') == nil)
            assert(env.get('CARGO_MANIFEST_DIR') == nil and env.get('PATH') == nil)
        ";
        connect(pages(), || run(script)).unwrap();
    }

    #[test]
    fn nothing_is_left_once_the_app_has_run() {
        connect(pages(), || run("env.get('NAMESPACE')")).unwrap();
        for call in ["env.get('NAMESPACE')", "log.warn('pears')"] {
            let error = run(call).unwrap_err();
            assert!(error.contains("no app with settings runs here"), "{error}");
        }
    }

    #[test]
    fn scripts_can_warn_with_and_without_fields() {
        let settings = pages();
        let script = "
            log.warn('no fields')
            log.warn('fields', { 'status', '409', 'error', 'in use' })
            log.warn('bytes \\xff', { 'error', '\\xff' })
            log.warn('keys', { status = 409 })
            assert(not pcall(log.warn))
            assert(not pcall(log.warn, 'a number', { 'status', 409 }))
        ";
        connect(settings.clone(), || run(script)).unwrap();
        assert_eq!(settings.volume.lock().unwrap().lines, 4);
    }

    #[test]
    fn a_line_says_which_app_and_deployment_it_is_from() {
        let settings = pages();
        let pending = read(&settings, b"pears", None);
        let expected = json!({
            "level": "warn",
            "app": "pages",
            "version": "1.2.0",
            "deployment": "pending",
            "message": "pears",
        });
        assert_eq!(pending, expected);
        settings.set_deployment(Version::new(7).unwrap());
        settings.set_deployment(Version::new(8).unwrap());
        assert_eq!(read(&settings, b"pears", None)["deployment"], json!(7));
    }

    #[test]
    fn a_line_of_an_app_that_hides_its_messages_has_nothing_from_it() {
        let name = Name::new("pages").unwrap();
        let logs = Arc::new(Logs::default());
        logs.open(&name);
        let version = Some("pears".to_owned());
        let settings = Settings::new(name.clone(), version, BTreeMap::new(), logs.clone());
        let settings = Arc::new(settings.hide_messages(true));
        let fields: &[&[u8]] = &[b"pears", b"pears"];
        let line = read(&settings, b"pears", Some(fields));
        let expected = json!({
            "level": "warn",
            "app": "pages",
            "deployment": "pending",
            "hidden": true,
        });
        assert_eq!(line, expected);

        // Operators still hear that there was a warning.
        connect(settings, || run("log.warn('pears')")).unwrap();
        let entries = logs.read(&name, 10).unwrap();
        assert_eq!(entries.len(), 1);
        let entry = entries[0].view();
        assert_eq!(entry["event"], "app_warning");
        assert!(!entry.to_string().contains("pears"), "{entry}");
    }

    #[test]
    fn fields_cannot_pass_for_what_the_host_says() {
        let fields: &[&[u8]] = &[b"app", b"desktop", b"deployment", b"1"];
        let line = read(&pages(), b"\",\"app\":\"desktop\"}\n{", Some(fields));
        assert_eq!(line["app"], "pages");
        assert_eq!(line["deployment"], "pending");
        assert_eq!(line["message"], "\",\"app\":\"desktop\"}\n{");
        let expected = json!({ "app": "desktop", "deployment": "1" });
        assert_eq!(line["fields"], expected);
    }

    #[test]
    fn a_line_controls_no_terminal() {
        let message = "\u{1b}[2J \u{9b}2J \u{7f} \u{202e} \u{2028} ünd";
        let line = pages().line(message.as_bytes(), None, Instant::now());
        let line = line.unwrap();
        assert!(!line.contains(['\u{1b}', '\u{9b}', '\u{7f}', '\u{202e}', '\u{2028}']));
        assert!(line.contains("ünd"));
        let read = serde_json::from_str::<Value>(&line).unwrap();
        assert_eq!(read["message"], message);
    }

    #[test]
    fn fields_that_are_no_pairs_are_named() {
        for fields in [&[][..], &[b"status".as_slice()][..]] {
            let line = read(&pages(), b"pears", Some(fields));
            assert!(line["problem"].is_string());
            assert!(line.get("fields").is_none());
        }
    }

    #[test]
    fn what_is_too_long_is_cut_between_characters() {
        let long = "ü".repeat(LONGEST_MESSAGE);
        let names = (0..=MOST_FIELDS).map(|number| number.to_string());
        let names = names.collect::<Vec<_>>();
        let fields = names
            .iter()
            .flat_map(|name| [name.as_bytes(), long.as_bytes()]);
        let fields = fields.collect::<Vec<_>>();
        // One byte in front, so that the limit is within a character.
        let line = read(&pages(), format!("a{long}").as_bytes(), Some(&fields));
        let message = line["message"].as_str().unwrap();
        assert_eq!(message.len(), LONGEST_MESSAGE - 1);
        assert!(!message.contains('\u{fffd}'));
        assert_eq!(line["truncated"], true);
        let fields = line["fields"].as_object().unwrap();
        assert_eq!(fields.len(), MOST_FIELDS);
        assert_eq!(fields["0"].as_str().unwrap().len(), LONGEST_VALUE);

        let exact = read(&pages(), &[b'a'; LONGEST_MESSAGE], None);
        assert!(exact.get("truncated").is_none());
    }

    #[test]
    fn all_workers_share_one_limit() {
        let settings = pages();
        let now = Instant::now();
        let written = std::thread::scope(|scope| {
            let workers = [(); 4].map(|()| {
                scope.spawn(|| {
                    let lines = (0..MOST_LINES).filter_map(|_| settings.line(b"a", None, now));
                    lines.count()
                })
            });
            let written = workers.map(|worker| worker.join().unwrap());
            written.into_iter().sum::<usize>()
        });
        assert_eq!(written, MOST_LINES as usize);

        // The next one says how many are missing, and the one after it no more.
        let later = now + TIME_FOR_LINES;
        let line = settings.line(b"a", None, later).unwrap();
        let line = serde_json::from_str::<Value>(&line).unwrap();
        assert_eq!(line["suppressed"], 3 * MOST_LINES);
        let next = settings.line(b"a", None, later).unwrap();
        assert!(!next.contains("suppressed"));
    }
}
