//! Runs an app: one VM for each core, each on a thread of its own, as OpenResty has one for each worker.

use std::{
    cell::Cell,
    collections::HashMap,
    ffi::CString,
    fmt::{self, Display},
    io::{self, Write},
    panic::{set_hook, take_hook},
    sync::{
        Arc, Mutex, MutexGuard, Once, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::{self, ThreadId},
    time::{Duration, Instant},
};

use luau_vm::{Limits, SharedThreads, StopHandle, Vm};
use sqlx_module::Pool;
use tokio::{
    sync::{Semaphore, mpsc, oneshot},
    time::timeout,
};

use crate::{
    app::App,
    body::{Body, Rooms},
    database::{self, Database},
    logs::{Failure, Reason},
    platform,
    queue::{Queue, Refused},
    sandbox::Packages,
    services::{self, Services},
    serving::{self, Answer, Head, NoAnswer, Request},
};

/// For each VM, as in the NeoCloud before this one. So is the time for a request.
const MOST_MEMORY: usize = 64 << 20;
const LONGEST_REQUEST: Duration = Duration::from_secs(10);
const LONGEST_START: Duration = Duration::from_secs(10);
/// So many requests wait until a VM is free. More are refused.
const WAITING_REQUESTS: usize = 1024;
/// A VM that ends starts again, but only once in this time.
const TIME_PER_START: Duration = Duration::from_secs(1);

/// Its VMs are stopped when this is dropped, also what they do in the background. Whoever waits for an answer holds this, so nobody does then.
pub struct RunningApp {
    /// For the files that the server answers with itself.
    pub app: Arc<App>,
    /// Those of the app's name, which other versions of it share.
    pub rooms: Rooms,
    /// Of this start, for all its VMs.
    pub services: Arc<Services>,
    requests: Arc<Queue<Request>>,
    stops: Arc<VmStops>,
}

impl Drop for RunningApp {
    fn drop(&mut self) {
        // First, so that no VM that ends starts again.
        self.requests.close();
        self.stops.stop_all();
    }
}

/// Why an app does not get requests.
#[derive(Debug)]
pub struct NotServing {
    /// As it was said, which can have anything in it that the app knows, unless [`App::hides_messages`].
    pub problem: String,
    /// The same without that.
    pub failure: Failure,
}

impl NotServing {
    fn new(problem: impl Into<String>, reason: Reason) -> Self {
        Self {
            problem: problem.into(),
            failure: reason.into(),
        }
    }
}

impl Display for NotServing {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.problem)
    }
}

impl RunningApp {
    /// Returns once the app serves in each VM. `port` is the one of the server, and `database` the app's own, which closes after its last VM.
    pub async fn start(
        app: Arc<App>,
        rooms: Rooms,
        vms: usize,
        port: u16,
        database: Option<Database>,
        services: Arc<Services>,
    ) -> Result<Self, NotServing> {
        if app.hides_messages() {
            hide_panics();
        }
        // If the start fails, dropping this stops the VMs.
        let running = Self {
            app: app.clone(),
            rooms,
            services,
            requests: Arc::new(Queue::new(WAITING_REQUESTS)),
            stops: Arc::default(),
        };
        let fail = |NotServing { problem, failure }| NotServing {
            problem: format!("{}: {problem}", app.name),
            failure,
        };
        let threads = SharedThreads::new(Pool::CONNECTIONS as usize);
        // With a database one after another, since `main.luau` can prepare tables and functions there. PostgreSQL fails if several do so at once, also
        // with `IF NOT EXISTS` or `OR REPLACE`.
        let at_once = if database.is_some() {
            1
        } else {
            running.services.most_starts()
        };
        let start_some = async |count: usize| {
            let (started, mut starts) = mpsc::unbounded_channel();
            for _ in 0..count {
                let vm = AppVm {
                    app: app.clone(),
                    services: running.services.clone(),
                    requests: running.requests.clone(),
                    room_for_answers: running.rooms.answers.clone(),
                    stops: running.stops.clone(),
                    port,
                    database: database.clone(),
                    threads: threads.clone(),
                    started: started.clone(),
                };
                let thread = thread::Builder::new()
                    .name(app.name.to_string())
                    .stack_size(Vm::STACK_SIZE);
                thread
                    .spawn(move || vm.keep_running())
                    .map_err(|error| NotServing::new(error.to_string(), Reason::Stopped))?;
            }
            // Only the threads have it then, so that `recv` ends with them.
            drop(started);
            for _ in 0..count {
                // Each thread tells it once, unless there was a panic.
                let started = starts.recv().await;
                let stopped = || NotServing::new("it stopped while it started", Reason::Stopped);
                started.unwrap_or_else(|| Err(stopped()))?;
            }
            Ok::<_, NotServing>(())
        };
        let mut left = vms;
        while left > 0 {
            let count = left.min(at_once);
            left -= count;
            let started = timeout(LONGEST_START, start_some(count)).await;
            let started = started.unwrap_or_else(|_| {
                let seconds = LONGEST_START.as_secs();
                let start = start_of(&app);
                let problem = format!("it has not come to {start} in {seconds} seconds");
                Err(NotServing::new(problem, Reason::TooSlow))
            });
            started.map_err(fail)?;
        }
        Ok(running)
    }

    pub async fn answer(&self, head: Head, body: Body) -> Result<Answer, NoAnswer> {
        // Before the VM can start the request, so its time is up there only once it is here.
        let start = Instant::now();
        let (answer, answered) = oneshot::channel();
        let request = Request {
            head,
            body,
            answer,
            arrived: start,
        };
        // Until this function ends, also because the client has gone.
        let _place = self
            .requests
            .add(request)
            .map_err(|refused| match refused {
                Refused::Full => NoAnswer::Busy,
                Refused::Closed => NoAnswer::Stopped,
            })?;
        let answered = timeout(LONGEST_REQUEST, answered).await;
        let answered = answered.map_err(|_| NoAnswer::TooLate)?;
        // Then this can be what the VM says about a request that it has stopped.
        if start.elapsed() >= LONGEST_REQUEST {
            return Err(NoAnswer::TooLate);
        }
        answered.unwrap_or(Err(NoAnswer::Stopped))
    }
}

/// What stops the VMs of an app. Each of its threads has one VM at a time. `None` once all of them are to end.
struct VmStops(Mutex<Option<HashMap<ThreadId, StopHandle>>>);

impl Default for VmStops {
    fn default() -> Self {
        Self(Mutex::new(Some(HashMap::new())))
    }
}

impl VmStops {
    /// Keeps the handle of this thread's VM, in place of the one before. `false` if the VMs are to end: then this one must not run.
    fn keep(&self, handle: StopHandle) -> bool {
        let mut handles = self.handles();
        let Some(handles) = handles.as_mut() else {
            return false;
        };
        handles.insert(thread::current().id(), handle);
        true
    }

    fn stop_all(&self) {
        let handles = self.handles().take();
        for handle in handles.into_iter().flat_map(HashMap::into_values) {
            handle.stop();
        }
    }

    fn handles(&self) -> MutexGuard<'_, Option<HashMap<ThreadId, StopHandle>>> {
        // Nothing panics while it is locked.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct AppVm {
    app: Arc<App>,
    services: Arc<Services>,
    requests: Arc<Queue<Request>>,
    room_for_answers: Arc<Semaphore>,
    stops: Arc<VmStops>,
    port: u16,
    database: Option<Database>,
    /// For queries of `@sqlx`, one for each connection. So those that wait hold up no other app.
    threads: SharedThreads,
    started: mpsc::UnboundedSender<Result<(), NotServing>>,
}

impl AppVm {
    /// Until the server does not want it any more, or the app has not come to `serve` in its first run.
    fn keep_running(self) {
        SHOWS_PANICS.set(!self.app.hides_messages());
        let was_started = Arc::new(AtomicBool::new(false));
        loop {
            let start = Instant::now();
            let result = self.run_once(&was_started);
            if !was_started.load(Relaxed) {
                // With a manifest, a script of the platform says the same.
                let no_start = format!("it ended without {}", start_of(&self.app));
                let not_serving = match result {
                    Err(problem) if problem != no_start => NotServing {
                        failure: failure_of(&self.app, &problem),
                        problem: to_show(&self.app, &problem).to_owned(),
                    },
                    _ => NotServing::new(no_start, Reason::NoHandler),
                };
                let _ = self.started.send(Err(not_serving));
                return;
            }
            if self.requests.is_closed() {
                return;
            }
            match result {
                Ok(()) => {
                    tell(&self.app, "it has closed its server, and starts again");
                    self.services.report_failure(Reason::Stopped.into());
                }
                Err(problem) => tell_error(&self.app, &self.services, &problem),
            }
            thread::sleep(TIME_PER_START.saturating_sub(start.elapsed()));
        }
    }

    fn run_once(&self, was_started: &Arc<AtomicBool>) -> Result<(), String> {
        let mut vm = Vm::new()?;
        let (app, services) = (self.app.clone(), self.services.clone());
        vm.report_failed_tasks(move |error| tell_error(&app, &services, &error));
        let is_for_platform = self.app.manifest.is_some();
        if is_for_platform {
            platform::add_require(&mut vm, self.app.clone())?;
        } else {
            Packages::DEPLOYED.add_require(&mut vm, self.app.clone())?;
        }
        vm.share_threads(self.threads.clone());
        vm.limit(Limits {
            time: None,
            memory: Some(MOST_MEMORY),
            request: Some(LONGEST_REQUEST),
        });
        let entry = self.app.entry();
        let of_app = CString::new(format!("@./{entry}")).map_err(|error| error.to_string())?;
        let (name, source) = if is_for_platform {
            (platform::MAIN_NAME, platform::MAIN)
        } else {
            let source = self.app.files.get(entry).unwrap_or_default();
            (of_app.as_c_str(), source)
        };
        let was_started = was_started.clone();
        let started = self.started.clone();
        let on_serve = move || {
            if !was_started.swap(true, Relaxed) {
                let _ = started.send(Ok(()));
            }
        };
        if !self.stops.keep(vm.stop_handle()) {
            return Ok(());
        }
        let run = || {
            let requests = self.requests.clone();
            let room = self.room_for_answers.clone();
            serving::connect(requests, self.port, room, on_serve, || vm.run(name, source))
        };
        services::connect(self.services.clone(), || {
            database::connect(self.database.clone(), run)
        })
    }
}

/// What the app has to call before it gets requests.
fn start_of(app: &App) -> &'static str {
    if app.manifest.is_some() {
        "`on_request` of `@neocloud/http`"
    } else {
        "`serve` of `@lute/net/server`"
    }
}

/// The whole error is for whoever has the server, unless the app hides it. Operators read only where it was.
fn tell_error(app: &App, services: &Services, problem: &str) {
    tell(app, to_show(app, problem));
    services.report_failure(failure_of(app, problem));
}

/// An error from a VM, which can have any text of the app in it, as the operator or a developer may see it.
fn to_show<'a>(app: &App, problem: &'a str) -> &'a str {
    if app.hides_messages() {
        HIDDEN
    } else {
        problem
    }
}

/// Without the place if the app hides its messages: a script can raise one that it has made up, with a value as the line.
fn failure_of(app: &App, problem: &str) -> Failure {
    if app.hides_messages() {
        Reason::Script.into()
    } else {
        Failure::of_script(app, problem)
    }
}

const HIDDEN: &str =
    "an error, whose text is hidden because an operator has given the app settings";

thread_local! {
    /// Each thread of a VM sets this. Any other can work for an app that hides its messages, such as with a query, so it shows nothing. Tests are on such
    /// threads too.
    static SHOWS_PANICS: Cell<bool> = const { Cell::new(cfg!(test)) };
}

/// From now on, a panic shows only its place, unless the thread is of an app that hides nothing. The text of a panic can quote a value.
fn hide_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let earlier = take_hook();
        set_hook(Box::new(move |info| {
            if SHOWS_PANICS.try_with(Cell::get).unwrap_or(false) {
                return earlier(info);
            }
            let place = info.location().map(ToString::to_string);
            let place = place.unwrap_or_default();
            // Goes on if nobody can read it.
            let _ = writeln!(io::stderr(), "a panic, whose text is hidden: {place}");
        }));
    });
}

/// Goes on if nobody can read it.
fn tell(app: &App, problem: impl Display) {
    let _ = writeln!(io::stderr(), "{}: {problem}", app.name);
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::{
        app::{AppFiles, MAIN, Name},
        kv_store::KvStore,
        manifest,
        policy::{Change, Policy},
        services::MOST_OPERATIONS,
    };

    use super::*;

    /// Starts an app that can read `TOKEN`, which is `apples` unless an operator sets it.
    async fn start_with(token: Option<&str>, script: &str) -> Result<RunningApp, NotServing> {
        let manifest =
            r#"{ "apis": ["neocloud:env", "neocloud:http"], "vars": { "TOKEN": "apples" } }"#;
        let files = BTreeMap::from([
            (MAIN.to_owned(), script.as_bytes().to_vec()),
            (manifest::FILE.to_owned(), manifest.into()),
        ]);
        let mut app = App::new(Name::new("shop").unwrap(), AppFiles::from(files)).unwrap();
        let mut policy = Policy::new(app.name.clone());
        policy.admit(&app, Change::FirstManual).unwrap();
        if let Some(token) = token {
            policy.set_plain("TOKEN", token).unwrap();
        }
        policy.prepare(&mut app, None).unwrap();
        let services = Arc::new(Services::new(&app, Arc::new(KvStore::in_memory())));
        RunningApp::start(Arc::new(app), Rooms::default(), 1, 0, None, services).await
    }

    #[tokio::test]
    async fn an_error_is_hidden_only_if_an_operator_has_set_something() {
        let script = "error(require('@neocloud/env').get('TOKEN'))";
        let shown = start_with(None, script).await.err().unwrap();
        assert!(shown.problem.contains("apples"), "{shown}");
        assert!(shown.failure.view().get("location").is_some());
        // The second one makes up a place from the value.
        let made_up = "error('./main.luau:' .. require('@neocloud/env').get('TOKEN') .. ': no', 0)";
        for (token, script) in [("pears", script), ("1", made_up)] {
            let hidden = start_with(Some(token), script).await.err().unwrap();
            assert_eq!(hidden.problem, format!("shop: {HIDDEN}"));
            assert_eq!(hidden.failure, Reason::Script.into());
        }
    }

    #[tokio::test]
    async fn an_app_without_a_handler_is_named_as_such_also_if_it_hides_its_messages() {
        for token in [None, Some("pears")] {
            let problem = start_with(token, "").await.err().unwrap();
            assert_eq!(problem.failure, Reason::NoHandler.into(), "{token:?}");
        }
    }

    #[tokio::test]
    async fn an_app_with_values_of_an_operator_prints_nothing() {
        // Luau's own `print` would call this.
        let script =
            "local value = setmetatable({}, { __tostring = function() error('printed') end })
            local kept = print
            kept(value)
            print(value)
            require('@neocloud/http').on_request(function() end)";
        assert!(start_with(None, script).await.is_err());
        start_with(Some("pears"), script).await.unwrap();
    }

    #[tokio::test]
    async fn each_of_many_vms_can_use_the_store_while_it_starts() {
        let manifest = r#"{ "apis": ["neocloud:http", "neocloud:kv"] }"#;
        let script = "require('@neocloud/kv').get('a')
            require('@neocloud/http').on_request(function() end)";
        let files = BTreeMap::from([
            (MAIN.to_owned(), script.as_bytes().to_vec()),
            (manifest::FILE.to_owned(), manifest.into()),
        ]);
        let app = App::new(Name::new("shop").unwrap(), AppFiles::from(files)).unwrap();
        let store = Arc::new(KvStore::in_memory());
        let services = Arc::new(Services::new(&app, store.clone()));
        // The calls wait for this, so that they are all there at the same time.
        let turn = store.turn_of(&app.name).lock_owned().await;
        let vms = MOST_OPERATIONS + 1;
        let start = RunningApp::start(Arc::new(app), Rooms::default(), vms, 0, None, services);
        let release = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            drop(turn);
        };
        let (started, ()) = tokio::join!(start, release);
        let running = started.unwrap_or_else(|problem| panic!("{problem}"));
        // Also those that are left over after the last full batch.
        assert_eq!(
            running.stops.handles().as_ref().map(HashMap::len),
            Some(vms)
        );
    }
}
