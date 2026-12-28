//! Runs an app: one VM for each core, each on a thread of its own, as OpenResty has one for each worker.

use std::{
    ffi::CString,
    fmt::Display,
    io::{self, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

use luau_vm::{Limits, Vm};
use tokio::{
    sync::{mpsc, oneshot},
    time::timeout,
};

use crate::{
    app::{App, MAIN},
    body::Body,
    queue::{Queue, Refused},
    sandbox::{Allowed, FilesOfApp, MODULES},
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

/// Its VMs end when this is dropped, once all of their tasks have.
pub struct RunningApp {
    requests: Arc<Queue<Request>>,
}

impl Drop for RunningApp {
    fn drop(&mut self) {
        self.requests.close();
    }
}

impl RunningApp {
    /// Returns once the app serves in each VM. `port` is the one of the server.
    pub async fn start(app: Arc<App>, vms: usize, port: u16) -> Result<Self, String> {
        // If the start fails, dropping this ends the VMs that have started.
        let running = Self {
            requests: Arc::new(Queue::new(WAITING_REQUESTS)),
        };
        let (started, mut starts) = mpsc::unbounded_channel();
        let fail = |problem: String| format!("{}: {problem}", app.name);
        for _ in 0..vms {
            let vm = AppVm {
                app: app.clone(),
                requests: running.requests.clone(),
                port,
                started: started.clone(),
            };
            let thread = thread::Builder::new()
                .name(app.name.to_string())
                .stack_size(Vm::STACK_SIZE);
            thread
                .spawn(move || vm.keep_running())
                .map_err(|error| fail(error.to_string()))?;
        }
        // Only the threads have it then, so that `recv` ends with them.
        drop(started);
        let all_started = async {
            for _ in 0..vms {
                // Each thread tells it once, unless there was a panic.
                let started = starts.recv().await;
                started.unwrap_or_else(|| Err("it stopped while it started".to_owned()))?;
            }
            Ok(())
        };
        match timeout(LONGEST_START, all_started).await {
            Ok(result) => result.map_err(fail)?,
            Err(_) => {
                let seconds = LONGEST_START.as_secs();
                return Err(fail(format!(
                    "it has not come to `serve` of `@lute/net/server` in {seconds} seconds"
                )));
            }
        }
        Ok(running)
    }

    pub async fn answer(&self, head: Head, body: Body) -> Result<Answer, NoAnswer> {
        let (answer, answered) = oneshot::channel();
        let request = Request { head, body, answer };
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
        answered.unwrap_or(Err(NoAnswer::Stopped))
    }
}

struct AppVm {
    app: Arc<App>,
    requests: Arc<Queue<Request>>,
    port: u16,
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
                let no_serve = "it ended without `serve` of `@lute/net/server`";
                let problem = result.err().unwrap_or_else(|| no_serve.to_owned());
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
        vm.add_require(FilesOfApp(self.app.clone()), MODULES, Allowed)?;
        vm.limit(Limits {
            time: None,
            memory: Some(MOST_MEMORY),
        });
        let name = CString::new(format!("@./{MAIN}")).expect("it has no zero byte");
        let source = self.app.files.get(MAIN).unwrap_or_default();
        let was_started = was_started.clone();
        let started = self.started.clone();
        let on_serve = move || {
            if !was_started.swap(true, Relaxed) {
                let _ = started.send(Ok(()));
            }
        };
        serving::connect(self.requests.clone(), self.port, on_serve, || {
            vm.run(&name, source)
        })
    }
}

/// Goes on if nobody can read it.
fn tell(app: &App, problem: impl Display) {
    let _ = writeln!(io::stderr(), "{}: {problem}", app.name);
}
