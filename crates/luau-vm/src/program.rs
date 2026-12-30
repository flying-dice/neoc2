//! What a host does with its process for the scripts and native libraries that run in it: its input, what is on the way out, and
//! its end.

use std::{
    ffi::c_int,
    io::{self, Read, Write},
    ptr,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use luau_sys::lua_isyieldable;
use neoc_module::interface::{FlushEntry, ReleaseEntry};
use tokio::sync::oneshot;

use crate::{
    TextError, flush_output,
    state::{NativeFunction, State, async_c_function, c_function},
    typed::{self, AsyncFunction},
};

/// How long [`end_program`] gives native libraries to write out what they have queued. For a host that does the same at another time.
pub const FLUSH_LIMIT: Duration = Duration::from_secs(2);

/// Whoever reads from stdin, or asks there.
static INPUT: Mutex<()> = Mutex::new(());

/// How many reads of native modules have been asked for and are not done. Such a read has [`INPUT`] only once a thread runs it.
static ASKED_FOR: AtomicUsize = AtomicUsize::new(0);

/// Held while a host has a question at the terminal, so that [`share_input`] waits for the answer. Apart from [`INPUT`], because a read
/// of a script can last for ever, and another program may get the input during one.
static QUESTION: Mutex<()> = Mutex::new(());

/// Set for good by [`share_input`]. Only under [`QUESTION`].
static IS_INPUT_SHARED: AtomicBool = AtomicBool::new(false);

/// Counts in [`ASKED_FOR`] until it is dropped.
struct AskedFor;

impl AskedFor {
    fn new() -> Self {
        ASKED_FOR.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for AskedFor {
    fn drop(&mut self) {
        ASKED_FOR.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Stdin, which nobody else who asks here reads until this is dropped.
pub struct Input {
    _lock: MutexGuard<'static, ()>,
    /// Only the one of a question has it.
    _question: Option<MutexGuard<'static, ()>>,
}

impl Input {
    /// What one read of stdin gives, up to 64 KiB: a line from a terminal, and from a pipe or a file what is there. It waits until
    /// there is something. `None` at the end of the input.
    pub fn read(&self) -> io::Result<Option<Vec<u8>>> {
        let mut input = vec![0; 1 << 16];
        let size = loop {
            match io::stdin().read(&mut input) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                #[cfg(unix)]
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => wait_for_input()?,
                result => break result?,
            }
        };
        input.truncate(size);
        Ok((size > 0).then_some(input))
    }
}

/// For the question of a host. It keeps others from reading until this is dropped, and has [`share_input`] wait that long. Nothing if one
/// reads already, or if a native module has asked for a read that has not begun yet, because that one would get what is typed next.
/// Nothing either once [`share_input`] has been called.
///
/// Limit: this knows only of those who ask or say so here. A library that reads stdin by itself, or that starts a program with the same
/// stdin and does not call [`share_input`], is not seen.
pub fn reserve_input() -> Option<Input> {
    let lock = INPUT.try_lock().ok()?;
    if ASKED_FOR.load(Ordering::SeqCst) != 0 {
        return None;
    }
    let question = question();
    (!has_shared_input()).then_some(Input {
        _lock: lock,
        _question: Some(question),
    })
}

/// As [`reserve_input`], but waits until nobody else reads, and is for reading: it has nothing to do with [`share_input`].
pub fn lock_input() -> Input {
    let lock = INPUT.lock().unwrap_or_else(PoisonError::into_inner);
    Input {
        _lock: lock,
        _question: None,
    }
}

fn question() -> MutexGuard<'static, ()> {
    QUESTION.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Says that another program is about to get the stdin of this one. Call it before that program starts. It waits for a question that is
/// being asked, and reads nothing. From its return on, [`reserve_input`] gives nothing, for the rest of the process and in every VM.
///
/// Nothing takes it back: what the other program has started can still have the input when it has ended.
pub fn share_input() {
    let _question = question();
    IS_INPUT_SHARED.store(true, Ordering::SeqCst);
}

/// Whether [`share_input`] has been called. It never waits.
pub fn has_shared_input() -> bool {
    IS_INPUT_SHARED.load(Ordering::SeqCst)
}

/// [`Input::read`], once nobody else reads.
pub fn read_input() -> io::Result<Option<Vec<u8>>> {
    lock_input().read()
}

/// Whoever starts a program can have set stdin so that a read does not wait.
#[cfg(unix)]
fn wait_for_input() -> io::Result<()> {
    let mut stdin = libc::pollfd {
        fd: libc::STDIN_FILENO,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: it is one, and stays there during the call.
    if unsafe { libc::poll(&mut stdin, 1, -1) } >= 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::Interrupted {
        return Ok(());
    }
    Err(error)
}

/// As for `@neoc/stdio`, what comes next is lost if nobody waits for this any more.
///
/// It is no `async fn`, whose first line would only run once the script waits. The script could have the host ask something before that.
fn read_for_script() -> impl Future<Output = Result<Option<Vec<u8>>, TextError>> {
    let asked_for = AskedFor::new();
    async move {
        let (sender, answer) = oneshot::channel();
        // Not `spawn_blocking`, which panics if the system gives no thread.
        let thread = thread::Builder::new().spawn(move || {
            let result = read_input();
            drop(asked_for);
            // Nobody listens if the script has ended.
            let _ = sender.send(result);
        });
        let result = match thread {
            Ok(_) => answer
                .await
                .unwrap_or_else(|gone| Err(io::Error::other(gone))),
            Err(error) => Err(error),
        };
        result.map_err(|error| TextError(error.to_string()))
    }
}

/// What native modules get as `read_input`.
pub(crate) const READ_INPUT: NativeFunction = async_c_function(|state: &State<'_>| {
    // Luau raises this too, but only once the read has begun, and what comes in next would be lost.
    // SAFETY: the call is running.
    if unsafe { lua_isyieldable(state.as_raw()) } == 0 {
        state.raise("attempt to yield across metamethod/C-call boundary");
    }
    // SAFETY: the C function gives this to `wait_for_call`.
    unsafe { read_for_script.prepare(state) }
});

/// What native modules get as `flush_output`.
pub(crate) const FLUSH_OUTPUT: NativeFunction =
    c_function(|state: State<'_>| typed::call(&flush_all_output, state));

/// What native modules get as `share_input`.
pub(crate) const SHARE_INPUT: NativeFunction =
    c_function(|state: State<'_>| typed::call(&share_input, state));

/// What `print` has left in C's buffer, and what Rust's stdout still has.
fn flush_all_output() {
    flush_output();
    // Nothing can be done if nobody can read it.
    let _ = io::stdout().flush();
}

/// The hooks of the libraries, each once.
static FLUSHES: Mutex<Vec<FlushEntry>> = Mutex::new(Vec::new());

/// Has [`flush_native_libraries`] call the hook of a library, as [`neoc_module::interface::FlushEntry`] says. For all VMs of the
/// process. One that is here already counts once, so this can be called each time that a library is loaded.
///
/// The library must never be unloaded.
pub fn flush_library_at_the_end(hook: FlushEntry) {
    add(&mut locked(&FLUSHES), hook, ptr::fn_addr_eq);
}

fn locked<T>(hooks: &Mutex<Vec<T>>) -> MutexGuard<'_, Vec<T>> {
    // Nothing panics while it is locked.
    hooks.lock().unwrap_or_else(PoisonError::into_inner)
}

fn add<T: Copy>(hooks: &mut Vec<T>, hook: T, is_same: fn(T, T) -> bool) {
    if !hooks.iter().any(|&known| is_same(known, hook)) {
        hooks.push(hook);
    }
}

/// Has each library with a hook write out what it has queued, all at the same time. Returns whether all of them said within
/// `limit` that they are done. A library that takes longer goes on by itself, and nobody waits for it here.
///
/// Without any hook, this returns at once and starts no thread.
pub fn flush_native_libraries(limit: Duration) -> bool {
    // A copy, so that no hook runs while the list is locked.
    let hooks = locked(&FLUSHES).clone();
    run_hooks(&hooks, limit)
}

fn run_hooks(hooks: &[FlushEntry], limit: Duration) -> bool {
    if hooks.is_empty() {
        return true;
    }
    let start = Instant::now();
    let milliseconds = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
    let (sender, answers) = mpsc::channel();
    let mut started = 0;
    for &hook in hooks {
        let sender = sender.clone();
        // A thread for each, so that one that hangs holds up neither the others nor the caller.
        let thread = thread::Builder::new().spawn(move || {
            // Nobody listens if it is late.
            let _ = sender.send(hook(milliseconds) == 1);
        });
        started += usize::from(thread.is_ok());
    }
    // Without a thread, a library counts as not done.
    let mut are_done = started == hooks.len();
    for _ in 0..started {
        match answers.recv_timeout(limit.saturating_sub(start.elapsed())) {
            Ok(is_done) => are_done &= is_done,
            Err(_) => return false,
        }
    }
    are_done
}

/// The release hooks of the libraries, each once.
static RELEASES: Mutex<Vec<ReleaseEntry>> = Mutex::new(Vec::new());

/// Has [`release_native_libraries`] call the hook of a library, as [`neoc_module::interface::ReleaseEntry`] says. For all VMs of
/// the process. One that is here already counts once, so this can be called each time that a library is loaded.
///
/// The library must never be unloaded.
pub fn release_library_at_exit(hook: ReleaseEntry) {
    add(&mut locked(&RELEASES), hook, ptr::fn_addr_eq);
}

/// Has each library with a release hook let go of what it has open for the VM of this thread, one after another. Only for when
/// that VM runs no more Luau because the program ends.
pub fn release_native_libraries() {
    // A copy, so that no hook runs while the list is locked.
    let hooks = locked(&RELEASES).clone();
    for hook in hooks {
        hook();
    }
}

/// Ends the process with this status. First, what `print` and Rust's stdout have gets out. Then native libraries let go of what
/// they have open for the VM of this thread, and then they write out what they have queued, for which they get [`FLUSH_LIMIT`].
///
/// Call it on the thread of the VM that ends the program.
///
/// Nothing else of the program runs any more: no destructor, and nothing that C or C++ has left for the end.
pub fn end_program(status: i32) -> ! {
    unsafe extern "C" {
        /// Of the C library on each system. Unlike `exit`, it does not first run what C++ has left for the end: that would take away what other
        /// VMs still use on their threads.
        safe fn _exit(status: c_int) -> !;
    }

    flush_all_output();
    release_native_libraries();
    flush_native_libraries(FLUSH_LIMIT);
    _exit(status)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    extern "C" fn done(_: u32) -> u32 {
        1
    }

    extern "C" fn not_done(_: u32) -> u32 {
        0
    }

    extern "C" fn hangs(_: u32) -> u32 {
        loop {
            thread::park();
        }
    }

    const LIMIT: Duration = Duration::from_millis(200);

    #[test]
    fn without_a_hook_all_is_done() {
        assert!(run_hooks(&[], Duration::ZERO));
    }

    #[test]
    fn all_must_be_done() {
        let long = Duration::from_secs(60);
        assert!(run_hooks(&[done, done], long));
        assert!(!run_hooks(&[done, not_done], long));
    }

    #[test]
    fn a_hook_that_hangs_holds_nothing_up() {
        let start = Instant::now();
        assert!(!run_hooks(&[hangs, done, hangs], LIMIT));
        // One deadline for all, not one after the other.
        let took = start.elapsed();
        assert!(took >= LIMIT && took < LIMIT * 20, "{took:?}");
    }

    #[test]
    fn a_hook_counts_once() {
        let mut hooks: Vec<FlushEntry> = Vec::new();
        for hook in [done, not_done, done, not_done] {
            add(&mut hooks, hook, ptr::fn_addr_eq);
        }
        assert_eq!(hooks.len(), 2);
    }

    thread_local! {
        static RELEASED: Cell<u32> = const { Cell::new(0) };
    }

    extern "C" fn release() {
        RELEASED.set(RELEASED.get() + 1);
    }

    #[test]
    fn a_release_hook_runs_once_each_time_on_the_calling_thread() {
        release_library_at_exit(release);
        release_library_at_exit(release);
        release_native_libraries();
        assert_eq!(RELEASED.get(), 1);
        release_native_libraries();
        assert_eq!(RELEASED.get(), 2);
    }

    /// One test, because what it shares stays shared for all of the process.
    #[test]
    fn only_one_at_a_time_has_the_input_and_a_shared_one_is_never_reserved() {
        let input = reserve_input().expect("no other test reads");
        assert!(reserve_input().is_none());
        let waits = thread::spawn(|| drop(lock_input()));
        thread::sleep(Duration::from_millis(20));
        assert!(!waits.is_finished());
        drop(input);
        waits.join().unwrap();
        // One that a script has asked for counts before anything runs it, and no more once it is dropped.
        let read = read_for_script();
        assert!(reserve_input().is_none());
        drop(read);
        // Sharing waits for a question.
        let input = reserve_input().expect("nobody reads any more");
        let waits = thread::spawn(share_input);
        thread::sleep(Duration::from_millis(20));
        assert!(!waits.is_finished());
        assert!(!has_shared_input());
        drop(input);
        waits.join().unwrap();
        assert!(has_shared_input());
        assert!(reserve_input().is_none());
        // It does not wait for a read, and a read still works.
        let input = lock_input();
        share_input();
        drop(input);
        drop(lock_input());
        assert!(reserve_input().is_none());
    }
}
