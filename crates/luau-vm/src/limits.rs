//! Stops a script that goes over what its host allows:
//! `decisions/2026-12-25-stop-a-script-at-its-limits.md`.

use std::{
    cell::{Cell, RefCell},
    ffi::{CStr, c_int, c_void},
    mem::MaybeUninit,
    ptr,
    sync::atomic::{AtomicPtr, Ordering},
    time::{Duration, Instant},
};

use luau_sys::*;

use crate::{vm::Error, watchdog::Alarm};

/// What a script may use. `None` is no limit.
#[derive(Clone, Copy, Debug, Default)]
pub struct Limits {
    /// How long one [`run`](crate::Vm::run) may take, also while the script waits.
    pub time: Option<Duration>,
    /// How many bytes the VM may hold, its own libraries included: about 0.35 MB. What Rust
    /// functions hold themselves, compiling and native code do not count.
    pub memory: Option<usize>,
}

/// Counts what one VM holds, and stops its script at a limit.
///
/// Luau has its address, so it stays where it is until the VM is closed.
pub(crate) struct Limiter {
    limits: Cell<Limits>,
    used: Cell<usize>,
    /// With more than this, garbage is due for collection.
    collect_above: Cell<usize>,
    main: Cell<*mut lua_State>,
    /// The state that a script runs on, or null if none does.
    script: Cell<*mut lua_State>,
    deadline: Cell<Option<Instant>>,
    /// How often the script went on although garbage was due.
    turns_waited: Cell<u32>,
    /// Why the script was stopped, for its host.
    stopped: RefCell<Option<Stopped>>,
}

struct Stopped {
    place: String,
    reason: String,
}

impl Limiter {
    pub fn new() -> Self {
        Self {
            limits: Cell::default(),
            used: Cell::new(0),
            collect_above: Cell::new(usize::MAX),
            main: Cell::new(ptr::null_mut()),
            script: Cell::new(ptr::null_mut()),
            deadline: Cell::new(None),
            turns_waited: Cell::new(0),
            stopped: RefCell::default(),
        }
    }

    /// A new main state that takes its memory through this limiter, or null.
    pub fn new_state(&self) -> *mut lua_State {
        // SAFETY: `allocate` does what Luau asks of an allocator. The caller keeps `self` in place.
        unsafe { lua_newstate(Some(allocate), ptr::from_ref(self).cast_mut().cast()) }
    }

    /// Must come before everything below.
    ///
    /// # Safety
    /// `main` must be an idle main state, and `self` must stay in place until it is closed. Call
    /// [`detach`](Self::detach) first.
    pub unsafe fn attach(&self, main: *mut lua_State) {
        self.main.set(main);
    }

    /// Closing the main state frees it before the last of its memory, so it is not used from here on.
    pub fn detach(&self) {
        self.collect_above.set(usize::MAX);
        self.main.set(ptr::null_mut());
    }

    /// The VM must be idle.
    pub fn set(&self, limits: Limits) {
        self.limits.set(limits);
        self.plan_collection();
        if self.used.get() > self.collect_above.get() / 2 {
            // It may be garbage from the time before the limit.
            self.collect(self.main.get());
        }
    }

    /// Runs a script within the limits. The VM must be idle, and `run` must not unwind.
    pub fn within(&self, run: impl FnOnce() -> Result<(), Error>) -> Result<(), Error> {
        let main = self.main.get();
        // Later than an `Instant` can be is never.
        let time = self.limits.get().time;
        self.deadline
            .set(time.and_then(|time| Instant::now().checked_add(time)));
        // SAFETY: the VM is open for as long as `alarm` lives, which is dropped below.
        let alarm = self
            .deadline
            .get()
            .map(|at| unsafe { Alarm::new(at, interrupt_of(main), INTERRUPT) })
            .transpose()
            .map_err(|error| format!("cannot limit the time of a script: {error}"))?;

        self.script.set(main);
        let result = run();
        self.script.set(ptr::null_mut());

        // First, so that it cannot stop the next script.
        drop(alarm);
        self.deadline.set(None);
        let stopped = self.stopped.take();
        // SAFETY: the VM is open.
        unsafe { interrupt_of(main) }.store(ptr::null_mut(), Ordering::Relaxed);
        let Some(Stopped { place, reason }) = stopped else {
            return result;
        };
        self.collect(main);
        Err(format!("{place}{reason}"))
    }

    /// Tells where a script runs, so that an error can name the line.
    pub fn runs_on(&self, script: *mut lua_State) {
        self.script.set(script);
    }

    /// The first reason counts: what follows can come from stopping.
    ///
    /// # Safety
    /// `l` must be alive.
    unsafe fn record_stop(&self, l: *mut lua_State, reason: String) {
        self.stopped.borrow_mut().get_or_insert_with(|| Stopped {
            // SAFETY: as above.
            place: unsafe { place(l) },
            reason,
        });
    }

    /// The running script needs more than the limit. Luau now raises an error that a script can
    /// catch. The one from [`interrupt`] it cannot.
    fn stop_for_memory(&self, limit: usize) {
        let script = self.script.get();
        if script.is_null() {
            return;
        }
        let limit = size_text(limit);
        let reason = format!("the script needs more memory than its limit of {limit}");
        // SAFETY: a script runs, so its state and the VM are alive.
        unsafe {
            self.record_stop(script, reason);
            interrupt_of(script).store(INTERRUPT, Ordering::Relaxed);
        }
    }

    fn is_too_late(&self) -> bool {
        self.deadline
            .get()
            .is_some_and(|deadline| deadline <= Instant::now())
    }

    /// Leaves half of what is free for garbage, and room for one more piece as large. With less than
    /// a sixteenth of the limit, a script near it would do nothing but collect.
    fn plan_collection(&self) {
        let used = self.used.get();
        let above = self.limits.get().memory.map_or(usize::MAX, |limit| {
            used.saturating_add((limit.saturating_sub(used) / 2).max(limit / 16))
        });
        self.collect_above.set(above);
    }

    /// Has [`interrupt`] called at the next place where Luau may collect, which is then the next
    /// time that something is made. Here, Luau is in the middle of something.
    fn request_collection(&self) {
        self.turns_waited.set(0);
        // SAFETY: only a limit asks for collections, and it is set while the VM is open.
        unsafe {
            lua_gc(self.main.get(), LUA_GCRESTART, 0); // Only sets a number.
            interrupt_of(self.main.get()).store(INTERRUPT, Ordering::Relaxed);
        }
    }

    /// Luau must be idle, or be about to collect or done with it, with `l` running.
    fn collect(&self, l: *mut lua_State) {
        // Luau goes on if it cannot move something to a smaller place, so that stops no script.
        let script = self.script.replace(ptr::null_mut());
        // SAFETY: as above, and it raises nothing: Luau catches what can fail in a collection.
        unsafe { lua_gc(l, LUA_GCCOLLECT, 0) };
        self.script.set(script);
        self.plan_collection();
    }

    /// Has loops, calls and returns pass without a call to [`interrupt`] again.
    fn stop_interrupting(&self, l: *mut lua_State) {
        // SAFETY: `l` is running.
        let interrupt = unsafe { interrupt_of(l) };
        interrupt.store(ptr::null_mut(), Ordering::Relaxed);
        // In this order. If the watchdog has just set it, the time is over by now.
        if self.is_too_late() || self.stopped.borrow().is_some() {
            interrupt.store(INTERRUPT, Ordering::Relaxed);
        }
    }
}

/// Luau's allocator, as `luaL_newstate` has it, but counted.
unsafe extern "C-unwind" fn allocate(
    limiter: *mut c_void,
    memory: *mut c_void,
    old_size: usize,
    new_size: usize,
) -> *mut c_void {
    // SAFETY: `new_state` gave Luau this address. `memory` is null or comes from here.
    unsafe {
        let limiter = &*limiter.cast::<Limiter>();
        let used = limiter.used.get() - old_size + new_size;
        // Luau counts on it that memory can always be made smaller.
        if new_size > old_size && used > limiter.collect_above.get() {
            if let Some(limit) = limiter.limits.get().memory
                && used > limit
            {
                limiter.stop_for_memory(limit);
                return ptr::null_mut();
            }
            limiter.request_collection();
        }
        if new_size == 0 {
            free(memory);
            limiter.used.set(used);
            return ptr::null_mut();
        }
        let memory = realloc(memory, new_size);
        if !memory.is_null() {
            limiter.used.set(used);
        }
        memory
    }
}

/// [`interrupt`], as Luau holds it.
const INTERRUPT: *mut () = interrupt as *mut ();

/// Once this is set, Luau calls it at each turn of a loop, call and return, and before and after
/// each step of a collection.
///
/// It stays set when a script is to stop, so a script that catches the error gets it again at once.
unsafe extern "C-unwind" fn interrupt(l: *mut lua_State, collecting: c_int) {
    /// Making something can take a while, and until then a loop is slower.
    const MOST_TURNS_TO_WAIT: u32 = 1000;

    let mut limiter = ptr::null_mut();
    // SAFETY: `l` is running. Only a limiter sets this, and only a VM from `new_state` has one that
    // does, which gave its address with the allocator.
    let limiter = unsafe {
        lua_getallocf(l, &mut limiter);
        &*limiter.cast::<Limiter>()
    };
    if collecting >= 0 {
        // Luau can take a collection here, but no error.
        if limiter.used.get() > limiter.collect_above.get() {
            limiter.collect(l);
            limiter.stop_interrupting(l);
        }
        return;
    }

    // From here on, native code relies on it that nothing in the VM changes.
    if limiter.is_too_late() {
        let limit = limiter.limits.get().time.unwrap_or_default();
        let reason = format!("the script takes longer than its limit of {limit:?}");
        // SAFETY: `l` is running.
        unsafe { limiter.record_stop(l, reason) };
    }
    if limiter.stopped.borrow().is_none() {
        let turns = limiter.turns_waited.get() + 1;
        limiter.turns_waited.set(turns);
        if turns >= MOST_TURNS_TO_WAIT {
            // The next larger piece of memory asks for a collection again.
            limiter.stop_interrupting(l);
        }
        return;
    }
    // SAFETY: `l` is running, and gets room for the value.
    unsafe {
        lua_rawcheckstack(l, 1);
        // The reason goes to the host. Only an error handler of the script could see this value.
        lua_pushnil(l);
        lua_error(l)
    }
}

/// Luau's `interrupt`, which another thread may set at any time.
///
/// # Safety
/// `l` must be alive, and its VM open for as long as the result is used.
unsafe fn interrupt_of<'vm>(l: *mut lua_State) -> &'vm AtomicPtr<()> {
    // SAFETY: as above. A function pointer that can be null has the size and place of a pointer.
    unsafe { AtomicPtr::from_ptr((&raw mut (*lua_callbacks(l)).interrupt).cast()) }
}

/// The line that `l` runs, as Luau puts it before an error, or nothing. Needs no memory of Luau's.
///
/// # Safety
/// `l` must be alive.
unsafe fn place(l: *mut lua_State) -> String {
    let mut function = MaybeUninit::<lua_Debug>::zeroed();
    // SAFETY: `lua_getinfo` fills in what "s" and "l" stand for, or returns 0. All zeros are valid.
    unsafe {
        for level in 0.. {
            if lua_getinfo(l, level, c"sl".as_ptr(), function.as_mut_ptr()) == 0 {
                break;
            }
            let function = function.assume_init_ref();
            // A function of C or Rust has no line.
            if function.currentline > 0 {
                let file = CStr::from_ptr(function.short_src).to_string_lossy();
                return format!("{file}:{}: ", function.currentline);
            }
        }
    }
    String::new()
}

fn size_text(size: usize) -> String {
    match size {
        0 => "0 bytes".into(),
        _ if size.is_multiple_of(1 << 20) => format!("{} MiB", size >> 20),
        _ if size.is_multiple_of(1 << 10) => format!("{} KiB", size >> 10),
        _ => format!("{size} bytes"),
    }
}
