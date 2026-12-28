//! Stops a script that goes over what its host allows:
//! `decisions/2026-12-25-stop-a-script-at-its-limits.md`.

use std::{
    cell::{Cell, OnceCell, RefCell},
    ffi::{c_int, c_void},
    io, ptr,
    sync::{
        Arc,
        atomic::{AtomicPtr, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use luau_sys::*;

use crate::{
    place::line_prefix,
    requests::{self, Requests},
    stop::{Stop, StopHandle},
    vm::Error,
    watchdog::Alarm,
};

/// What a script may use. `None` is no limit.
#[derive(Clone, Copy, Debug, Default)]
pub struct Limits {
    /// How long one [`run`](crate::Vm::run) may take, also while the script waits. Compiling the
    /// script counts too, but cannot be interrupted: if that takes too long, the script fails as it starts.
    /// So does a call of a Rust function or of one of Luau's own: the script stops once it returns.
    pub time: Option<Duration>,
    /// How many bytes the VM may hold while a script runs, its own libraries included: about 0.35 MB.
    /// Arguments of native functions on other threads count too, until the function has returned and the script has the result, if it still waits. A call that they do not fit for is an error that a script can catch.
    /// What Luau's parser, compiler and type checker hold for a script that calls them counts too, until they are done.
    /// What Rust functions hold themselves, compiling the script itself, native code and the VM of a `.config.luau`
    /// do not count.
    ///
    /// What the script no longer uses counts until it is collected, which happens as memory fills up. One
    /// piece that is larger than half of what is free can be refused before that, and all that one of these
    /// takes in one call is such a piece. With less than an eighth of the limit free, so can a smaller piece, and with less than a sixteenth any piece. Otherwise such a
    /// script would do nothing but collect. So choose a limit well above what a script keeps.
    pub memory: Option<usize>,
    /// How long each request may take that one of the host's own Luau files starts with [`request_functions`](crate::request_functions), also while it waits. One that takes longer is
    /// stopped, and the rest of the script goes on. For what runs outside of requests, this is how long it may be busy without a wait. It may wait for as long as it likes.
    ///
    /// The memory is for all requests together: a script that needs more is stopped with all of them.
    pub request: Option<Duration>,
}

const STOPPED_BY_HOST: &str = "the host has stopped the script";

/// Counts what one VM holds, and stops its script at a limit.
///
/// Luau has its address, so it stays where it is until the VM is closed.
pub(crate) struct Limiter {
    limits: Cell<Limits>,
    /// By the VM, and by Luau's own tools for its script, see [`count_memory`].
    used: Cell<usize>,
    /// The least since the last collection of ours. What is more can be garbage.
    least_used: Cell<usize>,
    /// With more than this, garbage is due for collection.
    collect_above: Cell<usize>,
    main: Cell<*mut lua_State>,
    /// The coroutine that runs, or the main state between two turns. Null if no script runs, or without a limit of the memory.
    memory_limited_coroutine: Cell<*mut lua_State>,
    deadline: Cell<Option<Instant>>,
    /// Whether `stopped` is for memory that was refused, and nothing has shown yet who asked for it.
    /// Luau asks for some during a collection too, and can do without.
    pending_refusal: Cell<bool>,
    /// Why the script was stopped, for its host.
    stopped: RefCell<Option<Stopped>>,
    /// What calls on other threads hold outside of Luau. Made when the first one does, because few scripts have some.
    held_by_calls: OnceCell<Arc<AtomicUsize>>,
    /// Made when a host first wants to stop the script itself.
    stop: OnceCell<Arc<Stop>>,
    pub requests: Requests,
}

/// Memory for a call on another thread. It counts until this is dropped, on whichever thread.
pub(crate) struct HeldByCall {
    bytes: usize,
    held_by_calls: Arc<AtomicUsize>,
}

impl Drop for HeldByCall {
    fn drop(&mut self) {
        self.held_by_calls.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

struct Stopped {
    /// From [`line_prefix`].
    prefix: String,
    reason: String,
}

impl Limiter {
    pub fn new() -> Self {
        Self {
            limits: Cell::default(),
            used: Cell::new(0),
            least_used: Cell::new(0),
            collect_above: Cell::new(usize::MAX),
            main: Cell::new(ptr::null_mut()),
            memory_limited_coroutine: Cell::new(ptr::null_mut()),
            pending_refusal: Cell::new(false),
            deadline: Cell::new(None),
            stopped: RefCell::default(),
            held_by_calls: OnceCell::new(),
            stop: OnceCell::new(),
            requests: Requests::new(),
        }
    }

    /// How much Luau may hold: what calls on other threads hold is not there for it.
    fn limit_of_luau(&self) -> Option<usize> {
        let limit = self.limits.get().memory?;
        Some(limit.saturating_sub(self.held_by_calls()))
    }

    pub fn held_by_calls(&self) -> usize {
        let held = self.held_by_calls.get();
        held.map_or(0, |held| held.load(Ordering::Relaxed))
    }

    /// Counts what a call on another thread holds, which must fit into [`room_for_call`]. Luau gets that much less until then.
    pub fn hold(&self, bytes: usize) -> HeldByCall {
        let held_by_calls = Arc::clone(self.held_by_calls.get_or_init(Arc::default));
        held_by_calls.fetch_add(bytes, Ordering::Relaxed);
        self.update_threshold();
        HeldByCall {
            bytes,
            held_by_calls,
        }
    }

    /// A new main state that takes its memory through this limiter, or null.
    ///
    /// # Safety
    /// `self` must stay in place until the state is closed.
    pub unsafe fn new_state(&self) -> *mut lua_State {
        // SAFETY: as above. `allocate` does what Luau asks of an allocator.
        unsafe { lua_newstate(Some(allocate), ptr::from_ref(self).cast_mut().cast()) }
    }

    /// Must come before everything below.
    ///
    /// # Safety
    /// `main` must be an idle main state, and `self` must stay in place until it is closed. Call
    /// [`detach`](Self::detach) before closing it.
    pub unsafe fn attach(&self, main: *mut lua_State) {
        self.main.set(main);
    }

    /// Closing the main state frees it before the last of its memory, so it is not used from here on.
    pub fn detach(&self) {
        // Without a limit, nothing asks for a collection.
        // SAFETY: the default has no limit, so no main state is needed.
        unsafe { self.set_limits(Limits::default()) };
        if let Some(stop) = self.stop.get() {
            stop.close();
        }
        self.main.set(ptr::null_mut());
    }

    /// # Safety
    /// A main state must be [attached](Self::attach), unless `limits` has none.
    pub unsafe fn set_limits(&self, limits: Limits) {
        self.limits.set(limits);
        self.plan_collection();
        let main = self.main.get();
        if !main.is_null() {
            // SAFETY: it is attached, and idle between two scripts.
            unsafe {
                self.requests.set_limit(main, limits.request);
                self.follow_resumes(limits.request.is_some() || self.stop.get().is_some());
            }
        }
    }

    pub fn has_limits(&self) -> bool {
        let limits = self.limits.get();
        limits.time.is_some()
            || limits.memory.is_some()
            || limits.request.is_some()
            || self.stop.get().is_some()
    }

    /// # Safety
    /// A main state must be [attached](Self::attach).
    pub unsafe fn stop_handle(&self) -> StopHandle {
        // SAFETY: as above. `detach` closes it before the VM is closed.
        let new = || unsafe {
            self.follow_resumes(true);
            Stop::new(interrupt_of(self.main.get()), TIME_IS_UP)
        };
        self.stop.get_or_init(new).handle()
    }

    /// Requests and a [`StopHandle`] both need this, so neither may take it away from the other.
    ///
    /// # Safety
    /// A main state must be [attached](Self::attach).
    unsafe fn follow_resumes(&self, is_needed: bool) {
        // SAFETY: as above.
        unsafe {
            (*lua_callbacks(self.main.get())).postresume = is_needed.then_some(after_resume);
        }
    }

    pub fn stop(&self) -> Option<&Arc<Stop>> {
        self.stop.get()
    }

    /// Runs a script within the limits.
    ///
    /// # Safety
    /// An idle main state must be [attached](Self::attach) until this returns, and `run` must not unwind.
    pub unsafe fn within(&self, run: impl FnOnce() -> Result<(), Error>) -> Result<(), Error> {
        if self.is_stopped_by_host() {
            return Err(STOPPED_BY_HOST.into());
        }
        let main = self.main.get();
        // Later than an `Instant` can be is never.
        let time = self.limits.get().time;
        self.deadline
            .set(time.and_then(|time| Instant::now().checked_add(time)));
        // SAFETY: the VM is open for as long as `alarm` lives, which is dropped below.
        let alarm = self
            .deadline
            .get()
            .map(|at| unsafe { Alarm::new(at, interrupt_of(main), TIME_IS_UP) })
            .transpose()
            .map_err(|error| format!("cannot limit the time of a script: {error}"))?;

        let result = run();

        // First, so that it cannot stop the next script.
        drop(alarm);
        self.requests.silence();
        self.deadline.set(None);
        let stopped = self.stopped.take();
        // SAFETY: the VM is open.
        unsafe { interrupt_of(main) }.store(ptr::null_mut(), Ordering::Relaxed);
        let Some(Stopped { prefix, reason }) = stopped else {
            return result;
        };
        // SAFETY: the script has ended.
        unsafe { self.collect(main) };
        Err(format!("{prefix}{reason}"))
    }

    /// Limits the memory from here on, and names the line of the coroutine that runs if it needs more.
    ///
    /// # Safety
    /// An idle main state must be [attached](Self::attach).
    pub unsafe fn start_script(&self) {
        let main = self.main.get();
        let Some(limit) = self.limit_of_luau() else {
            return;
        };
        // Nearly all of it is what an earlier script has left.
        if self.used.get() > least_between_collections(limit) {
            // SAFETY: nothing runs yet.
            unsafe { self.collect(main) };
        }
        self.memory_limited_coroutine.set(main);
        if self.used.get() > limit {
            // SAFETY: the main state is alive.
            unsafe { self.stop_for_memory() };
        }
    }

    /// Has the script stop at once if the time is up before it has begun, which compiling can cause, or if its host has stopped the VM before. The
    /// watchdog may need a moment, in which the script could do something.
    ///
    /// # Safety
    /// `script` must be alive.
    pub unsafe fn stop_if_too_late(&self, script: *mut lua_State) {
        if self.is_too_late() {
            // SAFETY: as above.
            unsafe { interrupt_of(script) }.store(TIME_IS_UP, Ordering::Relaxed);
        }
    }

    /// Before the loop resumes a coroutine. Fails if nothing can watch the time of requests.
    ///
    /// # Safety
    /// A script must be running [`within`](Self::within) the limits.
    pub unsafe fn begin_turn(&self) -> Result<(), Error> {
        if !self.requests.has_limit() {
            return Ok(());
        }
        // SAFETY: as above.
        unsafe {
            self.requests.begin_turn();
            if self.requests.has_to_look() {
                self.look_at_clock(self.main.get())
                    .map_err(|error| format!("cannot limit the time of a request: {error}"))?;
            }
        }
        Ok(())
    }

    /// Sees to it that somebody looks at the clock when the next time is up. For whatever changes in the middle of a turn which requests there are, or which one runs.
    ///
    /// # Safety
    /// As for [`Self::look_at_clock`].
    pub unsafe fn watch_requests(&self, l: *mut lua_State) {
        // SAFETY: as above.
        unsafe {
            if self.requests.has_to_look() && self.look_at_clock(l).is_err() {
                // Without an alarm, this looks at the clock each time.
                interrupt_of(l).store(TIME_IS_UP, Ordering::Relaxed);
            }
        }
    }

    /// Has Luau ask whether a request is late, if one is, and waits for the next time. This must be done after each time that the watchdog has set [`time_is_up`] for a request.
    ///
    /// # Safety
    /// `l` must be of a VM that is running a script [`within`](Self::within) the limits.
    unsafe fn look_at_clock(&self, l: *mut lua_State) -> io::Result<()> {
        // SAFETY: as above. `within` ends the new alarm.
        unsafe {
            let interrupt = interrupt_of(l);
            // First, so that this takes away nothing that an alarm of now has set. A collection can have become due meanwhile. If not, the next step of one takes this away.
            self.requests.silence();
            // Also so that `is_too_late` below sees what the host had done before it set the value that this takes away.
            interrupt.swap(INTERRUPT, Ordering::Acquire);
            self.requests.look_at_clock(l, interrupt, TIME_IS_UP)?;
            if self.requests.is_anything_late() {
                replace_interrupt(l, INTERRUPT, ASK_IF_LATE);
            }
            // The time of the whole script can have come before the line above took that away.
            if self.is_too_late() {
                interrupt.store(TIME_IS_UP, Ordering::Relaxed);
            }
        }
        Ok(())
    }

    /// Ends the limit of the memory, and looks at the clock a last time: a script that ended by
    /// itself, but too late, counts as stopped. The watchdog goes on until [`within`](Self::within) ends.
    ///
    /// # Safety
    /// A main state must be [attached](Self::attach).
    pub unsafe fn end_script(&self) {
        self.memory_limited_coroutine.set(ptr::null_mut());
        if self.is_too_late() {
            // SAFETY: as above.
            unsafe { self.record_time_stop(self.main.get()) };
        }
    }

    /// Names the line of this coroutine from here on if it needs too much memory. Returns what [`Self::restore_memory_attribution`] takes.
    ///
    /// # Safety
    /// The coroutine must be alive until then.
    pub unsafe fn attribute_memory_to(&self, coroutine: *mut lua_State) -> *mut lua_State {
        let before = self.memory_limited_coroutine.get();
        if !before.is_null() {
            self.memory_limited_coroutine.set(coroutine);
        }
        before
    }

    pub fn restore_memory_attribution(&self, before: *mut lua_State) {
        self.memory_limited_coroutine.set(before);
    }

    #[cfg(test)]
    pub fn used(&self) -> usize {
        self.used.get()
    }

    pub fn was_stopped(&self) -> bool {
        self.stopped.borrow().is_some()
    }

    /// The first reason counts: what follows can come from stopping.
    ///
    /// # Safety
    /// `l` must be alive.
    unsafe fn record_stop(&self, l: *mut lua_State, reason: String) {
        self.stopped.borrow_mut().get_or_insert_with(|| Stopped {
            // SAFETY: as above.
            prefix: unsafe { line_prefix(l) },
            reason,
        });
    }

    /// The running script needs more than the limit. Luau now raises an error that a script can
    /// catch. The one from [`interrupt`] comes again until the script has ended.
    ///
    /// # Safety
    /// `memory_limited_coroutine` must be alive.
    unsafe fn stop_for_memory(&self) {
        let coroutine = self.memory_limited_coroutine.get();
        let limit = size_text(self.limits.get().memory.unwrap_or(usize::MAX));
        let reason = format!("the script needs more memory than its limit of {limit}");
        if !self.was_stopped() {
            self.pending_refusal.set(true);
        }
        // SAFETY: as above.
        unsafe {
            self.record_stop(coroutine, reason);
            start_interrupting(coroutine);
        }
    }

    /// Does not set [`time_is_up`]: either that calls this, or the script has ended.
    ///
    /// # Safety
    /// `l` must be alive.
    unsafe fn record_time_stop(&self, l: *mut lua_State) {
        let reason = if self.is_stopped_by_host() {
            STOPPED_BY_HOST.into()
        } else {
            let limit = self.limits.get().time.unwrap_or_default();
            format!("the script takes longer than its limit of {limit:?}")
        };
        // SAFETY: as above.
        unsafe { self.record_stop(l, reason) };
    }

    /// When the time of the script is up, if that is limited.
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline.get()
    }

    pub fn is_stopped_by_host(&self) -> bool {
        self.stop.get().is_some_and(|stop| stop.is_stopped())
    }

    /// Also if the host has stopped the script.
    pub fn is_too_late(&self) -> bool {
        let is_late = |deadline| deadline <= Instant::now();
        self.is_stopped_by_host() || self.deadline.get().is_some_and(is_late)
    }

    /// Whether the VM may grow to `used`. If not, this stops its script. If it may, this asks Luau to collect when that is due.
    ///
    /// # Safety
    /// There may only be a limit while a main state is [attached](Self::attach), and a script for it only while that
    /// script is alive.
    unsafe fn prepare_growth(&self, used: usize) -> bool {
        if used <= self.collect_above.get() {
            return true;
        }
        // SAFETY: as above.
        unsafe {
            if let Some(limit) = self.limit_of_luau()
                && used > limit
                && !self.memory_limited_coroutine.get().is_null()
            {
                self.stop_for_memory();
                return false;
            }
            self.request_collection();
        }
        true
    }

    /// The VM holds only `used` from now on.
    fn shrink_to(&self, used: usize) {
        self.used.set(used);
        // Luau collects by itself too, and what that has freed is not room for garbage.
        self.least_used.set(self.least_used.get().min(used));
        self.update_threshold();
    }

    /// To be called when there can be no garbage.
    fn plan_collection(&self) {
        self.least_used.set(self.used.get());
        self.update_threshold();
    }

    /// Sets how much the VM may hold before the next collection. That leaves half of what was free after the last one for
    /// garbage, and room for one more piece as large. With little free, garbage gets [`least_between_collections`]
    /// all the same, up to the limit itself, and then nothing is collected before a piece is refused.
    /// It is never above the limit, so `prepare_growth` need only look at one of the two.
    fn update_threshold(&self) {
        let used = self.least_used.get();
        let threshold = self.limit_of_luau().map_or(usize::MAX, |limit| {
            let garbage = (limit.saturating_sub(used) / 2).max(least_between_collections(limit));
            used.saturating_add(garbage).min(limit)
        });
        self.collect_above.set(threshold);
    }

    /// Has [`interrupt`] called at the next place where Luau may collect, which is then the next
    /// time that something is made. Here, Luau is in the middle of something.
    ///
    /// # Safety
    /// A main state must be [attached](Self::attach).
    unsafe fn request_collection(&self) {
        // SAFETY: as above.
        unsafe {
            lua_gc(self.main.get(), LUA_GCRESTART, 0); // Only sets a number.
            start_interrupting(self.main.get());
        }
    }

    /// # Safety
    /// `l` must be alive. Luau must be idle, or be about to collect or done with it, with `l` running.
    pub unsafe fn collect(&self, l: *mut lua_State) {
        // What was refused before, a script had asked for.
        self.pending_refusal.set(false);
        // SAFETY: as above, and it raises nothing: Luau catches what can fail in a collection.
        unsafe { lua_gc(l, LUA_GCCOLLECT, 0) };
        self.excuse_pending_refusal();
        self.plan_collection();
    }

    /// The refusal was during a collection, so it stops no script.
    fn excuse_pending_refusal(&self) {
        if self.pending_refusal.take() {
            self.stopped.take();
        }
    }

    /// Before and after each step of a collection that Luau does by itself. Here the VM may change,
    /// but Luau cannot take an error.
    ///
    /// `phase` is 0 before a step. After one it is the phase in which the step began, and only the
    /// first, which is 0 too, asks for no memory.
    ///
    /// # Safety
    /// `l` must be running, and Luau at such a step.
    unsafe fn at_collection_step(&self, l: *mut lua_State, phase: c_int) {
        if phase > 0 {
            self.excuse_pending_refusal();
        }
        // What was refused before this step, a script had asked for.
        self.pending_refusal.set(false);
        if self.used.get() > self.collect_above.get() {
            // SAFETY: as above.
            unsafe { self.collect(l) };
        }
        if !self.was_stopped() {
            // SAFETY: `l` is running.
            unsafe { stop_interrupting(l) };
        }
    }
}

/// Collects all garbage of the VM of `l`, in a function that it calls. This way, what Luau is refused
/// meanwhile stops no script.
///
/// # Safety
/// `l` must be running a call in a [`Vm`](crate::Vm).
pub(crate) unsafe fn collect(l: *mut lua_State) {
    // SAFETY: as above. The state of every `Vm` is from `new_state`.
    unsafe { limiter_of(l).collect(l) };
}

/// How many bytes a call on another thread can hold.
///
/// # Safety
/// `l` must be running a call in a [`Vm`](crate::Vm).
pub(crate) unsafe fn room_for_call(l: *mut lua_State) -> usize {
    // SAFETY: as above.
    let limiter = unsafe { limiter_of(l) };
    let limit = limiter.limit_of_luau();
    limit.map_or(usize::MAX, |limit| limit.saturating_sub(limiter.used.get()))
}

/// Counts what a call on another thread holds, which must fit into [`room_for_call`].
///
/// # Safety
/// As for [`room_for_call`].
pub(crate) unsafe fn hold_for_call(l: *mut lua_State, bytes: usize) -> HeldByCall {
    // SAFETY: as above.
    let limiter = unsafe { limiter_of(l) };
    let held = limiter.hold(bytes);
    if limiter.used.get() > limiter.collect_above.get() {
        // What was little garbage before can be too much for what Luau still gets.
        // SAFETY: as above.
        unsafe { limiter.collect(l) };
    }
    held
}

/// The error if there is no room for a call. Unlike after what Luau is refused, a script can go on: it can wait for some of its calls.
///
/// # Safety
/// As for [`room_for_call`].
pub(crate) unsafe fn no_room_for_call(l: *mut lua_State) -> String {
    // SAFETY: as above.
    let limit = unsafe { limiter_of(l) }.limits.get().memory;
    format!(
        "no memory for the arguments of this call: with what the script and its waiting calls hold, that is more than the limit of {}",
        size_text(limit.unwrap_or(usize::MAX))
    )
}

/// Counts memory that Luau's own tools take beside the allocator. False if the script must do without.
///
/// # Safety
/// `l` must be running a call in a [`Vm`](crate::Vm).
pub(crate) unsafe fn count_memory(l: *mut lua_State, size: usize) -> bool {
    // SAFETY: as above.
    unsafe {
        let limiter = limiter_of(l);
        let used = limiter.used.get().saturating_add(size);
        let allowed = limiter.prepare_growth(used);
        if allowed {
            limiter.used.set(used);
        }
        allowed
    }
}

/// Takes back what [`count_memory`] has counted, once the tool has freed it.
///
/// # Safety
/// As for [`count_memory`], which must have counted as much.
pub(crate) unsafe fn uncount_memory(l: *mut lua_State, size: usize) {
    // SAFETY: as above.
    let limiter = unsafe { limiter_of(l) };
    limiter.shrink_to(limiter.used.get() - size);
}

/// Luau's allocator, as `luaL_newstate` has it, but counted.
unsafe extern "C-unwind" fn allocate(
    limiter: *mut c_void,
    memory: *mut c_void,
    old_size: usize,
    new_size: usize,
) -> *mut c_void {
    #[cfg(test)]
    if new_size > old_size && crate::tests::is_allocation_refused() {
        return ptr::null_mut();
    }
    // SAFETY: `new_state` gave Luau this address. `memory` is null or comes from here. There is only a
    // limit while a main state is attached, and a script for it only while that script is alive.
    unsafe {
        let limiter = &*limiter.cast::<Limiter>();
        // More than an address can count is over any limit, and `realloc` refuses it.
        let used = (limiter.used.get() - old_size).saturating_add(new_size);
        // Luau counts on it that memory can always be made smaller.
        if new_size > old_size && !limiter.prepare_growth(used) {
            return ptr::null_mut();
        }
        if new_size == 0 {
            free(memory);
            limiter.shrink_to(used);
            return ptr::null_mut();
        }
        let memory = realloc(memory, new_size);
        if !memory.is_null() {
            limiter.used.set(used);
        }
        memory
    }
}

/// [`interrupt`] and what takes its place, as Luau holds them.
const INTERRUPT: *mut () = interrupt as *mut ();
const TIME_IS_UP: *mut () = time_is_up as *mut ();
const ASK_IF_LATE: *mut () = ask_if_late as *mut ();

/// Once this is set, Luau calls it at each turn of a loop, call and return, and before and after
/// each step of a collection. It is set while a collection is due, and from when a script is to stop
/// until it has ended. So a script that catches the error gets it again at once.
///
/// `phase` is negative at a turn, call or return, and otherwise as in
/// [`at_collection_step`](Limiter::at_collection_step).
///
/// At a turn, call or return an error is possible, but native code relies on it that nothing in the VM
/// changes. So a collection waits for a step of Luau's own, however long a script goes on without
/// making something, and one large piece can be refused before that, while there is garbage.
unsafe extern "C-unwind" fn interrupt(l: *mut lua_State, phase: c_int) {
    // SAFETY: `l` is running, and only a limiter sets this.
    unsafe {
        let limiter = limiter_of(l);
        if phase >= 0 {
            limiter.at_collection_step(l, phase);
        } else if limiter.was_stopped() {
            raise_stop(l)
        }
    }
}

/// Luau calls this once a coroutine waits or has ended, whoever has resumed it. If the host has stopped the script, what the coroutine has left for its end must not run: a Rust function starts without any of the
/// places where [`interrupt`] could prevent that.
unsafe extern "C-unwind" fn after_resume(coroutine: *mut lua_State) {
    // SAFETY: called by Luau with a coroutine that is alive, and only a limiter sets this.
    unsafe {
        let limiter = limiter_of(coroutine);
        if limiter.is_stopped_by_host() {
            drop_finalizers(coroutine);
        }
        if limiter.requests.has_limit() {
            requests::after_resume(limiter, coroutine);
        }
    }
}

/// # Safety
/// As for [`interrupt`], at a turn, call or return.
unsafe fn raise_stop(l: *mut lua_State) -> ! {
    // SAFETY: as above.
    unsafe {
        lua_rawcheckstack(l, 1);
        // The reason goes to the host. Only an error handler of the script could see this value.
        lua_pushnil(l);
        lua_error(l)
    }
}

/// What the watchdog and a [`StopHandle`] set in place of [`interrupt`]. If the time of the whole script is up, or the host has stopped it, nothing takes its place until that has ended.
unsafe extern "C-unwind" fn time_is_up(l: *mut lua_State, phase: c_int) {
    // SAFETY: as in `interrupt`.
    unsafe {
        let limiter = limiter_of(l);
        if phase >= 0 {
            interrupt(l, phase);
        } else if limiter.is_too_late() {
            limiter.record_time_stop(l);
            interrupt(l, phase);
        } else {
            if limiter.look_at_clock(l).is_err() {
                // Without an alarm, this looks at the clock each time.
                interrupt_of(l).store(TIME_IS_UP, Ordering::Relaxed);
            }
            ask_if_late(l, phase);
        }
    }
}

/// Is there in place of [`interrupt`] while a request or background work is late, so that only those are stopped.
unsafe extern "C-unwind" fn ask_if_late(l: *mut lua_State, phase: c_int) {
    // SAFETY: as in `interrupt`.
    unsafe {
        let requests = &limiter_of(l).requests;
        if phase < 0 && requests.stop_if_late(l) {
            raise_stop(l);
        }
        if !requests.is_anything_late() {
            // As in `look_at_clock`, a collection can have become due.
            replace_interrupt(l, ASK_IF_LATE, INTERRUPT);
        }
        interrupt(l, phase);
    }
}

/// # Safety
/// `l` must be from [`Limiter::new_state`], and its VM open for as long as the result is used.
pub(crate) unsafe fn limiter_of<'vm>(l: *mut lua_State) -> &'vm Limiter {
    let mut limiter = ptr::null_mut();
    // SAFETY: as above. `new_state` gave the limiter with the allocator.
    unsafe {
        lua_getallocf(l, &mut limiter);
        &*limiter.cast()
    }
}

/// Has Luau call [`interrupt`], unless the time is up.
///
/// # Safety
/// `l` must be alive.
unsafe fn start_interrupting(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe { replace_interrupt(l, ptr::null_mut(), INTERRUPT) }
}

/// Has loops, calls and returns pass without a call to [`interrupt`] again, unless the time is up.
///
/// # Safety
/// `l` must be alive.
unsafe fn stop_interrupting(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe { replace_interrupt(l, INTERRUPT, ptr::null_mut()) }
}

/// Does nothing if something else is set, so [`time_is_up`] stays.
///
/// # Safety
/// `l` must be alive.
unsafe fn replace_interrupt(l: *mut lua_State, from: *mut (), to: *mut ()) {
    // SAFETY: as above.
    let field = unsafe { interrupt_of(l) };
    let _ = field.compare_exchange(from, to, Ordering::Relaxed, Ordering::Relaxed);
}

/// Luau's `interrupt`. Another thread may set it at any time, while Luau runs. Luau reads it atomically:
/// see `atomic_interrupt.h` in `luau-sys`.
///
/// # Safety
/// `l` must be alive, and its VM open for as long as the result is used.
unsafe fn interrupt_of<'vm>(l: *mut lua_State) -> &'vm AtomicPtr<()> {
    // SAFETY: as above. A function pointer that can be null has the size and place of a pointer.
    unsafe { AtomicPtr::from_ptr((&raw mut (*lua_callbacks(l)).interrupt).cast()) }
}

/// How much a script may use after a collection before the next one, at least. Otherwise a script near its
/// limit would do nothing but collect.
fn least_between_collections(limit: usize) -> usize {
    limit / 16
}

fn size_text(size: usize) -> String {
    match size {
        0 => "0 bytes".into(),
        _ if size.is_multiple_of(1 << 20) => format!("{} MiB", size >> 20),
        _ if size.is_multiple_of(1 << 10) => format!("{} KiB", size >> 10),
        _ => format!("{size} bytes"),
    }
}

/// How long the script on `l` may still take. Infinite without a limit.
///
/// # Safety
/// As [`limiter_of`].
pub(crate) unsafe fn seconds_left(l: *mut lua_State) -> f64 {
    // SAFETY: as above.
    let deadline = unsafe { limiter_of(l) }.deadline();
    deadline.map_or(f64::INFINITY, |deadline| {
        deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f64()
    })
}

/// Ends the time of the script that runs on `l`, as if its limit had just passed.
///
/// # Safety
/// `l` must be running a script of a [`Vm`](crate::Vm) that limits the time.
#[cfg(test)]
pub(crate) unsafe fn end_time(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe {
        limiter_of(l).deadline.set(Some(Instant::now()));
        interrupt_of(l).store(TIME_IS_UP, Ordering::Relaxed);
    }
}
