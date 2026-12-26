//! Stops a script that goes over what its host allows:
//! `decisions/2026-12-25-stop-a-script-at-its-limits.md`.

use std::{
    cell::{Cell, RefCell},
    ffi::{c_int, c_void},
    ptr,
    sync::atomic::{AtomicPtr, Ordering},
    time::{Duration, Instant},
};

use luau_sys::*;

use crate::{
    place::line_prefix,
    scope::{Reason, RunEnd},
    tasks::end_if_memory_was_refused,
    vm::Error,
};

/// What a script may use. `None` is no limit.
#[derive(Clone, Copy, Debug, Default)]
pub struct Limits {
    /// How long one [`run`](crate::Vm::run) may take, also while the script waits. Compiling the
    /// script counts too, but cannot be interrupted: if that takes too long, the script fails as it starts.
    /// So does a call of a Rust function or of one of Luau's own: the script stops once it returns.
    ///
    /// It is not for the VM of a [worker](crate::Vm::add_workers), which has the time of its script.
    pub time: Option<Duration>,
    /// How many bytes the VM may hold while a script runs, its own libraries included: about 0.35 MB.
    /// What Rust functions hold themselves, compiling, native code and the VM of a `.config.luau` do not count.
    ///
    /// What the script no longer uses counts until it is collected, which happens as memory fills up. One
    /// piece that is larger than half of what is free can be refused before that. With less than an eighth
    /// of the limit free, so can a smaller piece, and with less than a sixteenth any piece. Otherwise such a
    /// script would do nothing but collect. So choose a limit well above what a script keeps.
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
    /// The coroutine that runs, or the script between two turns. Null if no script runs, or without a limit of the memory.
    memory_limited_coroutine: Cell<*mut lua_State>,
    /// Whether `stopped` is for memory that was refused, and nothing has shown yet who asked for it.
    /// Luau asks for some during a collection too, and can do without.
    pending_refusal: Cell<bool>,
    /// Why the script was stopped, for its host.
    stopped: RefCell<Option<Stopped>>,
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
            collect_above: Cell::new(usize::MAX),
            main: Cell::new(ptr::null_mut()),
            memory_limited_coroutine: Cell::new(ptr::null_mut()),
            pending_refusal: Cell::new(false),
            stopped: RefCell::default(),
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
        self.main.set(ptr::null_mut());
    }

    /// # Safety
    /// A main state must be [attached](Self::attach), unless `limits` has none.
    pub unsafe fn set_limits(&self, limits: Limits) {
        self.limits.set(limits);
        self.plan_collection();
    }

    /// When the time of a script is up that starts now, if it has a limit.
    pub fn deadline(&self) -> Option<Instant> {
        // Later than an `Instant` can be is never.
        let time = self.limits.get().time?;
        Instant::now().checked_add(time)
    }

    /// Runs a script within the limits, until it ends or this ends it.
    ///
    /// # Safety
    /// An idle main state must be [attached](Self::attach) until this returns, and `run` must not unwind.
    pub unsafe fn within(
        &self,
        end: &RunEnd,
        run: impl FnOnce() -> Result<(), Error>,
    ) -> Result<(), Error> {
        let main = self.main.get();
        let alarm = end.watch_deadline();
        let _alarm =
            alarm.map_err(|error| format!("cannot limit the time of a script: {error}"))?;
        // SAFETY: the VM is open until this is detached below.
        unsafe { end.attach(interrupt_of(main)) };

        let result = self.limit_error_or(run());

        // First, so that nothing that comes later can stop the next script.
        end.detach();
        // Also if the script could not even be loaded.
        end.end_for(Reason::Finished);
        let was_stopped = self.stopped.take().is_some();
        // SAFETY: the VM is open.
        unsafe { interrupt_of(main) }.store(ptr::null_mut(), Ordering::Relaxed);
        if was_stopped {
            // SAFETY: the script has ended.
            unsafe { self.collect(main) };
        }
        result
    }

    /// If a limit has stopped the script, that is what to tell of it, and not what came of the stop, also if that is an `Ok`.
    pub fn limit_error_or(&self, result: Result<(), Error>) -> Result<(), Error> {
        match &*self.stopped.borrow() {
            Some(Stopped { prefix, reason }) => Err(format!("{prefix}{reason}")),
            None => result,
        }
    }

    /// Limits the memory from here on, and names the line of `script` if it needs more.
    ///
    /// # Safety
    /// `script` must be a new state that is about to run, and alive until [`end_script`](Self::end_script).
    /// Nothing else may run in the VM.
    pub unsafe fn start_script(&self, script: *mut lua_State) {
        let Some(limit) = self.limits.get().memory else {
            return;
        };
        // Nearly all of it is what an earlier script has left.
        if self.used.get() > least_between_collections(limit) {
            // SAFETY: nothing runs yet.
            unsafe { self.collect(script) };
        }
        self.memory_limited_coroutine.set(script);
        if self.used.get() > limit {
            // SAFETY: `script` is that state.
            unsafe { self.stop_for_memory(limit) };
        }
    }

    /// Ends the limits of a run that is over. The first time is before anybody hears how it went. The second, in `Vm::run_script`, is for a script that
    /// could not even start, and does nothing after the first.
    ///
    /// # Safety
    /// A main state must be [attached](Self::attach).
    pub unsafe fn end_script(&self, end: &RunEnd) {
        self.memory_limited_coroutine.set(ptr::null_mut());
        // Looks at the clock a last time: the workers of the script can have taken a while. A worker has no time of its own.
        if end.is_script() && (end.reason() == Some(Reason::Limit) || end.is_past_deadline()) {
            // If no limit has stopped the script, it has ended by itself or while it waited, but too late, so there is no line to name.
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
    unsafe fn stop_for_memory(&self, limit: usize) {
        let coroutine = self.memory_limited_coroutine.get();
        let limit = size_text(limit);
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

    /// Does nothing if a limit has stopped the script before, such as that of memory.
    ///
    /// # Safety
    /// `l` must be alive.
    unsafe fn record_time_stop(&self, l: *mut lua_State) {
        if self.was_stopped() {
            return;
        }
        let limit = self.limits.get().time.unwrap_or_default();
        let reason = format!("the script takes longer than its limit of {limit:?}");
        // SAFETY: as above.
        unsafe { self.record_stop(l, reason) };
    }

    fn plan_collection(&self) {
        self.collect_above.set(self.collection_threshold());
    }

    /// How much the VM may hold before the next collection. That leaves half of what is free for
    /// garbage, and room for one more piece as large. With little free, garbage gets [`least_between_collections`]
    /// all the same, up to the limit itself, and then nothing is collected before a piece is refused.
    /// It is never above the limit, so `allocate` need only look at one of the two.
    fn collection_threshold(&self) -> usize {
        let used = self.used.get();
        self.limits.get().memory.map_or(usize::MAX, |limit| {
            let garbage = (limit.saturating_sub(used) / 2).max(least_between_collections(limit));
            used.saturating_add(garbage).min(limit)
        })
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
        if new_size > old_size && used > limiter.collect_above.get() {
            if let Some(limit) = limiter.limits.get().memory
                && used > limit
                && !limiter.memory_limited_coroutine.get().is_null()
            {
                limiter.stop_for_memory(limit);
                return ptr::null_mut();
            }
            limiter.request_collection();
        }
        if new_size == 0 {
            free(memory);
            limiter.used.set(used);
            // Luau collects by itself too, and what that has freed is not room for garbage.
            let above = limiter.collect_above.get();
            limiter
                .collect_above
                .set(above.min(limiter.collection_threshold()));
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
/// each step of a collection. It is set while a collection is due, and when memory was refused. What ends a run for good
/// takes its place: see `run_end.rs`.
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
        if phase >= 0 {
            at_collection_step(l, phase);
        } else if limiter_of(l).was_stopped() {
            // Only now, because Luau can do without what it was refused during a collection. What a step or `collect` has not excused by here, the
            // script had asked for.
            end_if_memory_was_refused(l);
            raise_for_limit(l, l);
        }
    }
}

/// Raises an error, and notes the line that this coroutine is at for the host. The first line counts.
///
/// # Safety
/// `l` must be running a script of a [`Vm`](crate::Vm) that a limit has stopped, and the coroutine must be alive.
pub(crate) unsafe fn raise_for_limit(l: *mut lua_State, coroutine: *mut lua_State) -> ! {
    // SAFETY: as above.
    unsafe {
        limiter_of(l).record_time_stop(coroutine);
        lua_rawcheckstack(l, 1);
        // The reason goes to the host. Only an error handler of the script could see this value.
        lua_pushnil(l);
        lua_error(l)
    }
}

/// See [`Limiter::at_collection_step`].
///
/// # Safety
/// `l` must be running a script of a [`Vm`](crate::Vm), and Luau at such a step.
pub(crate) unsafe fn at_collection_step(l: *mut lua_State, phase: c_int) {
    // SAFETY: as above.
    unsafe { limiter_of(l).at_collection_step(l, phase) };
}

/// # Safety
/// `l` must be from [`Limiter::new_state`], and its VM open for as long as the result is used.
unsafe fn limiter_of<'vm>(l: *mut lua_State) -> &'vm Limiter {
    let mut limiter = ptr::null_mut();
    // SAFETY: as above. `new_state` gave the limiter with the allocator.
    unsafe {
        lua_getallocf(l, &mut limiter);
        &*limiter.cast()
    }
}

/// Has Luau call [`interrupt`], unless the run is over.
///
/// # Safety
/// `l` must be alive.
unsafe fn start_interrupting(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe { replace_interrupt(l, ptr::null_mut(), INTERRUPT) }
}

/// Has loops, calls and returns pass without a call to [`interrupt`] again, unless the run is over.
///
/// # Safety
/// `l` must be alive.
unsafe fn stop_interrupting(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe { replace_interrupt(l, INTERRUPT, ptr::null_mut()) }
}

/// Does nothing if something else is set, so what ends a run stays.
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
pub(crate) unsafe fn interrupt_of<'vm>(l: *mut lua_State) -> &'vm AtomicPtr<()> {
    // SAFETY: as above. A function pointer that can be null has the size and place of a pointer.
    unsafe { AtomicPtr::from_ptr((&raw mut (*lua_callbacks(l)).interrupt).cast()) }
}

/// How much a script may use after a collection before the next one, at least. Otherwise a script near its
/// limit would do nothing but collect.
fn least_between_collections(limit: usize) -> usize {
    limit / 16
}

pub(crate) fn size_text(size: usize) -> String {
    match size {
        0 => "0 bytes".into(),
        _ if size.is_multiple_of(1 << 30) => format!("{} GiB", size >> 30),
        _ if size.is_multiple_of(1 << 20) => format!("{} MiB", size >> 20),
        _ if size.is_multiple_of(1 << 10) => format!("{} KiB", size >> 10),
        _ => format!("{size} bytes"),
    }
}

/// Ends the time of the script that runs on `l`, as if its limit had just passed.
///
/// # Safety
/// `l` must be running a script of a [`Vm`](crate::Vm) that limits the time.
#[cfg(test)]
pub(crate) unsafe fn end_time(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe {
        crate::tasks::with_tasks(l, |tasks| tasks.end().end_for(Reason::Limit));
    }
}
