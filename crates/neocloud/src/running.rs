//! Runs an app: one VM for each core, each on a thread of its own, as OpenResty has one for each worker.

use std::{
    collections::HashMap,
    ffi::CString,
    fmt::Display,
    io::{self, Write},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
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

impl RunningApp {
    /// Returns once the app serves in each VM. `port` is the one of the server, and `database` the app's own, which closes after its last VM.
    pub async fn start(
        app: Arc<App>,
        rooms: Rooms,
        vms: usize,
        port: u16,
        database: Option<Database>,
        services: Arc<Services>,
    ) -> Result<Self, String> {
        // If the start fails, dropping this stops the VMs.
        let running = Self {
            app: app.clone(),
            rooms,
            services,
            requests: Arc::new(Queue::new(WAITING_REQUESTS)),
            stops: Arc::default(),
        };
        let fail = |problem: String| format!("{}: {problem}", app.name);
        let threads = SharedThreads::new(Pool::CONNECTIONS as usize);
        // With a database one after another, since `main.luau` can prepare tables and functions there. PostgreSQL fails if several do so at once, also
        // with `IF NOT EXISTS` or `OR REPLACE`.
        let at_once = if database.is_some() { 1 } else { vms };
        let start_some = async || {
            let (started, mut starts) = mpsc::unbounded_channel();
            for _ in 0..at_once {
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
                    .map_err(|error| error.to_string())?;
            }
            // Only the threads have it then, so that `recv` ends with them.
            drop(started);
            for _ in 0..at_once {
                // Each thread tells it once, unless there was a panic.
                let started = starts.recv().await;
                started.unwrap_or_else(|| Err("it stopped while it started".to_owned()))?;
            }
            Ok(())
        };
        for _ in 0..vms / at_once {
            let started = timeout(LONGEST_START, start_some()).await;
            let started = started.unwrap_or_else(|_| {
                let seconds = LONGEST_START.as_secs();
                let start = start_of(&app);
                Err(format!("it has not come to {start} in {seconds} seconds"))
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
    started: mpsc::UnboundedSender<Result<(), String>>,
}

impl AppVm {
    /// Until the server does not want it any more, or the app has not come to `serve` in its first run.
    fn keep_running(self) {
        let was_started = Arc::new(AtomicBool::new(false));
        loop {
            let start = Instant::now();
            let result = self.run_once(&was_started);
            if !was_started.load(Relaxed) {
                let no_start = || format!("it ended without {}", start_of(&self.app));
                let problem = result.err().unwrap_or_else(no_start);
                let _ = self.started.send(Err(problem));
                return;
            }
            if self.requests.is_closed() {
                return;
            }
            let ended = "it has closed its server, and starts again";
            tell(&self.app, result.err().unwrap_or_else(|| ended.to_owned()));
            thread::sleep(TIME_PER_START.saturating_sub(start.elapsed()));
        }
    }

    fn run_once(&self, was_started: &Arc<AtomicBool>) -> Result<(), String> {
        let mut vm = Vm::new()?;
        let app = self.app.clone();
        vm.report_failed_tasks(move |error| tell(&app, error));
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

/// Goes on if nobody can read it.
fn tell(app: &App, problem: impl Display) {
    let _ = writeln!(io::stderr(), "{}: {problem}", app.name);
}
