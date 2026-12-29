//! Requests: parts of a script with a time limit of their own. One that takes too long is stopped, and everything else in the VM goes on.
//! `decisions/2026-12-28-stop-a-request-and-not-its-app.md` says why it works like this.
//!
//! Each coroutine has the number of its request, which it gets from the coroutine that makes it. Once a request is over, its number is in no list any more, and what is left of it is background work, as
//! is what never was in a request. Nothing is left of one that was stopped: its coroutines are closed.
//!
//! Luau tells when a coroutine is resumed and when it stops running, whoever resumes it. So the time of background work stands still while a request runs in it, and we see at once when a request is over.
//!
//! A script that runs must not look at the clock all the time. So an alarm rings when the next time is up, and [`Requests::look_at_clock`] notes when that was. Whatever had to end by then is late. While
//! anything is, each loop turn, call and return asks [`Requests::stop_if_late`].

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    ffi::{c_int, c_void},
    io, mem,
    ops::Bound,
    ptr,
    sync::atomic::AtomicPtr,
    time::{Duration, Instant},
};

use luau_sys::*;

use crate::{
    limits::limiter_of,
    place::line_prefix,
    schedule::Coroutine,
    state::{NativeFunction, raise},
    tasks::{resume_with_finalizers, spawn, with_tasks},
    vm::Offer,
    watchdog::Alarm,
};

/// Of a request. They count up, and requests start in the order they came: none ends before one with a smaller number, also if it has waited longer.
/// So the first in the list is also the first whose time is up.
pub(crate) type Number = usize;

/// For what runs outside of any request.
const NONE: Number = 0;

/// What a VM has in requests, and the time that each may take.
pub(crate) struct Requests {
    limit: Cell<Option<Duration>>,
    last_number: Cell<Number>,
    open: RefCell<BTreeMap<Number, Request>>,
    /// The request that runs, or [`NONE`]. It may have resumed background work, which then runs for it.
    running: Cell<Number>,
    /// What `running` was before each of the coroutines was resumed that run inside each other.
    before: RefCell<Vec<Number>>,
    /// When the turn began, and later by what requests have taken in it. The time of background work counts from here.
    background_start: Cell<Instant>,
    /// Since when a request runs. The time of background work stands still from here on.
    paused_since: Cell<Option<Instant>>,
    /// Why background work was stopped in this turn, until that is reported.
    stopped_background: RefCell<Option<String>>,
    /// When somebody has last looked at the clock.
    now: Cell<Instant>,
    /// For the first time after `now` that is up, or an earlier one. It stays here after it has rung, until somebody looks at the clock.
    alarm: RefCell<Option<(Instant, Alarm)>>,
}

struct Request {
    end: Instant,
    /// What was started for it. It is over when this has ended.
    root: Coroutine,
    /// All that Luau has not freed yet, with the root. It tells when it frees one.
    coroutines: BTreeSet<Coroutine>,
    /// To a table in Luau's registry with the root, which it keeps, and what to call if the request is stopped.
    reference: c_int,
    /// Set when somebody sees that its time is up. From then on it can only be stopped, whatever its coroutines still do.
    is_late: bool,
    /// Why, once it has been stopped while it ran.
    stopped: Option<String>,
}

/// One whose time is up.
pub(crate) struct LateRequest {
    pub number: Number,
    pub reference: c_int,
    /// None if a script has closed it before. Then what it has left goes on.
    pub reason: Option<String>,
}

/// The places in the table of [`Request::reference`].
const ROOT_IN_TABLE: c_int = 1;
pub(crate) const ON_STOPPED_IN_TABLE: c_int = 2;

impl Requests {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            limit: Cell::new(None),
            last_number: Cell::new(NONE),
            open: RefCell::default(),
            running: Cell::new(NONE),
            background_start: Cell::new(now),
            before: RefCell::default(),
            paused_since: Cell::new(None),
            stopped_background: RefCell::default(),
            now: Cell::new(now),
            alarm: RefCell::default(),
        }
    }

    pub fn has_limit(&self) -> bool {
        self.limit.get().is_some()
    }

    /// # Safety
    /// `main` must be the idle main state of a [`Vm`](crate::Vm).
    pub unsafe fn set_limit(&self, main: *mut lua_State, limit: Option<Duration>) {
        self.limit.set(limit);
        // SAFETY: as above.
        let callbacks = unsafe { &mut *lua_callbacks(main) };
        callbacks.userthread = limit.map(|_| follow_coroutine as _);
        callbacks.preresume = limit.map(|_| before_resume as _);
        callbacks.postresume = limit.map(|_| after_resume as _);
    }

    /// When the first request has to end.
    pub fn first_end(&self) -> Option<Instant> {
        let open = self.open.borrow();
        open.first_key_value().map(|(_, request)| request.end)
    }

    /// When background work has to end that runs now. If it runs for a request, its time begins once that of the request is up. Otherwise a late request could
    /// take what others need too with it, such as a generator. Nothing if that is later than an `Instant` can be.
    fn background_end(&self) -> Option<Instant> {
        let open = self.open.borrow();
        let request = open.get(&self.running.get());
        let start = request.map_or(self.background_start.get(), |request| request.end);
        start.checked_add(self.limit.get()?)
    }

    /// Whether somebody has to [look at the clock](Self::look_at_clock), because no alarm rings when the next time is up.
    fn needs_alarm(&self) -> bool {
        let Some(next) = self.next_end() else {
            return false;
        };
        let alarm = self.alarm.borrow();
        alarm.as_ref().is_none_or(|(at, _)| *at > next)
    }

    /// The first time after `now` that is up.
    fn next_end(&self) -> Option<Instant> {
        let now = self.now.get();
        let open = self.open.borrow();
        let end_of_request = open
            .values()
            .map(|request| request.end)
            .find(|end| *end > now);
        let end_of_background = self.background_end().filter(|end| *end > now);
        end_of_request.into_iter().chain(end_of_background).min()
    }

    /// Before the loop resumes a coroutine.
    pub fn begin_turn(&self) {
        self.running.set(NONE);
        self.before.borrow_mut().clear();
        self.paused_since.set(None);
        self.background_start.set(Instant::now());
        self.stopped_background.take();
    }

    /// Makes this the request that runs, if it is still open.
    fn run_inside(&self, number: Number) {
        self.running.set(number);
        let is_request = self.open.borrow().contains_key(&number);
        match (self.paused_since.get(), is_request) {
            (None, true) => self.paused_since.set(Some(Instant::now())),
            (Some(since), false) => {
                self.paused_since.set(None);
                let start = self.background_start.get();
                self.background_start.set(start + since.elapsed());
            }
            _ => {}
        }
    }

    /// Background work runs for the request that has resumed it. Returns whether another request runs now.
    fn enter(&self, number: Number) -> bool {
        let outside = self.running.get();
        self.before.borrow_mut().push(outside);
        let is_other = number != outside && self.open.borrow().contains_key(&number);
        if is_other {
            self.run_inside(number);
        }
        is_other
    }

    /// Returns whether another request runs now, or none any more.
    fn return_from(&self) -> bool {
        let outside = self.before.borrow_mut().pop().unwrap_or(NONE);
        let is_other = outside != self.running.get();
        if is_other {
            self.run_inside(outside);
        }
        is_other
    }

    /// If a request has just ended, takes it out of the list and returns the reference to release. If it was stopped, that is up to the loop.
    ///
    /// # Safety
    /// The coroutine must be alive, and have just stopped running.
    unsafe fn end_with(&self, coroutine: Coroutine) -> Option<c_int> {
        let limit = self.limit.get()?;
        // SAFETY: as above.
        let (number, status) = unsafe { (number_of(coroutine), lua_status(coroutine)) };
        if matches!(status, LUA_YIELD | LUA_BREAK) {
            return None;
        }
        let mut open = self.open.borrow_mut();
        let request = open.get_mut(&number)?;
        // What it has called can have been stopped in its place, which gives it an error without a reason.
        if request.is_late {
            request.stopped.get_or_insert_with(|| too_long(limit));
        }
        if request.is_late || request.root != coroutine {
            return None;
        }
        let ended = open.remove(&number)?;
        // What it had resumed, or what is left of it, now runs for whatever is outside.
        let mut outside = NONE;
        for before in self.before.borrow_mut().iter_mut() {
            if *before == number {
                *before = outside;
            }
            outside = *before;
        }
        Some(ended.reference)
    }

    /// If the request of this coroutine was stopped, nothing may run for it any more, whoever gets control now and resumes or closes what is left. So this closes all that does not run. What runs
    /// around this one ends with an error, and then comes here too.
    ///
    /// # Safety
    /// The coroutine must be alive, and have just stopped running.
    unsafe fn close_if_stopped(&self, coroutine: Coroutine) {
        // SAFETY: as above.
        let number = unsafe { number_of(coroutine) };
        let is_stopped = (self.open.borrow().get(&number)).is_some_and(|request| request.is_late);
        if is_stopped {
            // SAFETY: as above. If it has not ended, it has yielded, and who has resumed it gets no values.
            unsafe {
                self.close_coroutines(coroutine, number);
                drop_finalizers(coroutine);
                if lua_status(coroutine) == LUA_YIELD {
                    lua_resetthread(coroutine);
                }
            }
        }
    }

    /// If a script has closed the request that this is part of, takes it out of the list and returns the reference to release.
    ///
    /// # Safety
    /// The coroutine must be alive.
    unsafe fn take_closed_of(&self, coroutine: Coroutine) -> Option<c_int> {
        // SAFETY: as above.
        let number = unsafe { number_of(coroutine) };
        let mut open = self.open.borrow_mut();
        let request = open.get(&number)?;
        // The root itself is not over if it runs again.
        // SAFETY: as above.
        if request.root == coroutine || !unsafe { is_closed(coroutine, request) } {
            return None;
        }
        open.remove(&number).map(|request| request.reference)
    }

    /// If this is the root of a request, the request is over, and the caller releases the reference. For one that a script has closed, before anything is put on its stack again.
    ///
    /// # Safety
    /// The coroutine must be alive.
    pub unsafe fn take_closed_root(&self, coroutine: Coroutine) -> Option<c_int> {
        // SAFETY: as above.
        let number = unsafe { number_of(coroutine) };
        let mut open = self.open.borrow_mut();
        let request = open.get(&number)?;
        if request.root != coroutine || request.is_late {
            return None;
        }
        open.remove(&number).map(|request| request.reference)
    }

    /// Whether somebody has to [look at the clock](Self::look_at_clock) now, because something else runs than before.
    pub fn has_to_look(&self) -> bool {
        self.needs_alarm() || self.is_anything_late()
    }

    /// Finds out what is late, and sets the alarm for what comes next. Fails if nothing can watch the time.
    ///
    /// # Safety
    /// `l` must be alive. `interrupt` must be the one of the VM, and stay until [`Self::silence`].
    pub unsafe fn look_at_clock(
        &self,
        l: *mut lua_State,
        interrupt: &AtomicPtr<()>,
        time_is_up: *mut (),
    ) -> io::Result<()> {
        self.silence();
        self.now.set(Instant::now());
        // SAFETY: as above.
        unsafe { self.stop_waiting(l) };
        if let Some(next) = self.next_end() {
            // SAFETY: as above.
            let alarm = unsafe { Alarm::new(next, interrupt, time_is_up)? };
            *self.alarm.borrow_mut() = Some((next, alarm));
        }
        Ok(())
    }

    /// Has the coroutines fail that wait for a request whose time is up, before whatever runs now can resume or close one. What runs is stopped by [`Self::stop_if_late`]. The loop does the rest.
    ///
    /// # Safety
    /// `l` must be alive.
    unsafe fn stop_waiting(&self, l: *mut lua_State) {
        let now = self.now.get();
        let mut open = self.open.borrow_mut();
        for request in open.values_mut().take_while(|request| request.end <= now) {
            // SAFETY: as above.
            if request.is_late || unsafe { is_closed(l, request) } {
                continue;
            }
            request.is_late = true;
            for &coroutine in &request.coroutines {
                // SAFETY: as above. Those in the list are not freed yet.
                unsafe {
                    if is_about_to_be_freed(coroutine) == 0
                        && lua_costatus(l, coroutine) == LUA_COSUS
                    {
                        fail_suspended(coroutine);
                    }
                }
            }
        }
    }

    /// As far as is known since the last look at the clock. A request that is late can be resumed by one that is not, until the loop stops it.
    pub fn is_anything_late(&self) -> bool {
        let ends = [self.first_end(), self.background_end()];
        ends.into_iter().flatten().any(|end| end <= self.now.get())
    }

    /// After this, nothing sets the `interrupt` any more.
    pub fn silence(&self) {
        self.alarm.take();
    }

    /// Whether the coroutine that runs has to stop.
    ///
    /// # Safety
    /// `l` must be running.
    pub unsafe fn stop_if_late(&self, l: *mut lua_State) -> bool {
        let Some(limit) = self.limit.get() else {
            return false;
        };
        // SAFETY: as above.
        let number = unsafe { number_of(l) };
        let mut open = self.open.borrow_mut();
        // What is left of a request that is over is background work, also before the loop knows.
        // SAFETY: as above.
        let request = (open.get_mut(&number)).filter(|request| !unsafe { is_closed(l, request) });
        // SAFETY: as above.
        let line = || unsafe { line_prefix(l) };
        // The first reason counts: what follows comes from stopping.
        if let Some(request) = request {
            if request.end > self.now.get() {
                return false;
            }
            (request.stopped).get_or_insert_with(|| line() + &too_long(limit));
        } else {
            drop(open);
            if self.background_end().is_none_or(|end| end > self.now.get()) {
                return false;
            }
            self.stopped_background.borrow_mut().get_or_insert_with(|| {
                line() + &format!("a task was busy for longer than its limit of {limit:?}")
            });
        }
        true
    }

    /// The reason if this coroutine has failed because it was stopped. That of a request is told later, by [`Self::next_late`].
    ///
    /// # Safety
    /// The coroutine must be alive.
    pub unsafe fn why_stopped(&self, coroutine: Coroutine) -> Option<Stopped> {
        if !self.has_limit() {
            return None;
        }
        // SAFETY: as above.
        let number = unsafe { number_of(coroutine) };
        let open = self.open.borrow();
        // SAFETY: as above.
        let request =
            (open.get(&number)).filter(|request| !unsafe { is_closed(coroutine, request) });
        match request {
            Some(request) => request.stopped.is_some().then_some(Stopped::Request),
            None => self.stopped_background.take().map(Stopped::Background),
        }
    }

    /// All requests that have to be stopped, or were, the first one first. They stay in the list until [`Self::forget`].
    ///
    /// # Safety
    /// `main` must be the idle main state.
    pub unsafe fn late(&self, main: *mut lua_State) -> Vec<LateRequest> {
        let mut late = Vec::new();
        let Some(limit) = self.limit.get() else {
            return late;
        };
        let now = Instant::now();
        let mut open = self.open.borrow_mut();
        // Also so for each that was stopped while it ran.
        for (&number, request) in open
            .iter_mut()
            .take_while(|(_, request)| request.end <= now)
        {
            // SAFETY: the main state is alive.
            let is_closed = unsafe { is_closed(main, request) };
            late.push(LateRequest {
                number,
                reference: request.reference,
                reason: (!is_closed)
                    .then(|| request.stopped.take().unwrap_or_else(|| too_long(limit))),
            });
        }
        late
    }

    /// Takes a request out of the list that a script has ended with `coroutine.close`, and returns the reference to release. Nothing tells of that when it happens.
    ///
    /// # Safety
    /// `l` must be alive.
    pub unsafe fn take_closed(&self, l: *mut lua_State) -> Option<c_int> {
        let mut open = self.open.borrow_mut();
        // SAFETY: as above.
        let mut closed = open.extract_if(.., |_, request| unsafe { is_closed(l, request) });
        closed.next().map(|(_, request)| request.reference)
    }

    /// The request that the coroutine is part of, which can be over.
    ///
    /// # Safety
    /// The coroutine must be alive.
    pub unsafe fn number_of(&self, coroutine: Coroutine) -> Number {
        // SAFETY: as above.
        unsafe { number_of(coroutine) }
    }

    /// Closes the coroutines of a request that do not run, so that nothing can resume them. As with Luau's `coroutine.close`, but what they have left for their end does not run. Those that run stay in
    /// the list, so that the loop closes them once nothing of the request runs. Otherwise a script that keeps one would keep all that is on its stack.
    ///
    /// # Safety
    /// `l` must be running a call, or have just stopped.
    pub unsafe fn close_coroutines(&self, l: *mut lua_State, number: Number) {
        // One after the other, because Luau may collect meanwhile, and then takes what it frees out of the list.
        let mut next = self.coroutine_after(number, Bound::Unbounded);
        while let Some(coroutine) = next {
            // SAFETY: as above. It is not freed, as it was just in the list, and nothing here collects until it is closed.
            unsafe {
                let status = lua_costatus(l, coroutine);
                if !matches!(status, LUA_CORUN | LUA_CONOR) {
                    self.leave(coroutine);
                    if is_about_to_be_freed(coroutine) == 0
                        && matches!(status, LUA_COSUS | LUA_COERR)
                    {
                        lua_resetthread(coroutine);
                    }
                }
            }
            // Only its place in the order counts, also if Luau has freed it meanwhile.
            next = self.coroutine_after(number, Bound::Excluded(coroutine));
        }
    }

    fn coroutine_after(&self, number: Number, start: Bound<Coroutine>) -> Option<Coroutine> {
        let open = self.open.borrow();
        let mut rest = open
            .get(&number)?
            .coroutines
            .range((start, Bound::Unbounded));
        rest.next().copied()
    }

    /// The caller releases the reference.
    pub fn forget(&self, number: Number) {
        self.open.borrow_mut().remove(&number);
    }

    /// Forgets all requests, and gives each reference to `release`.
    pub fn end(&self, mut release: impl FnMut(c_int)) {
        for request in mem::take(&mut *self.open.borrow_mut()).into_values() {
            release(request.reference);
        }
    }

    /// The number of the new request. It ends at `end`, or later: see [`Number`].
    fn open(&self, mut end: Instant, root: Coroutine, reference: c_int) -> Number {
        if let Some((_, last)) = self.open.borrow().last_key_value() {
            end = end.max(last.end);
        }
        let number = self.last_number.get() + 1;
        self.last_number.set(number);
        let request = Request {
            end,
            root,
            coroutines: BTreeSet::new(),
            reference,
            is_late: false,
            stopped: None,
        };
        self.open.borrow_mut().insert(number, request);
        number
    }

    /// Makes a coroutine part of this request, and no longer of the one that it was in.
    ///
    /// # Safety
    /// The coroutine must be alive.
    unsafe fn join(&self, coroutine: Coroutine, number: Number) {
        // SAFETY: as above.
        unsafe { self.leave(coroutine) };
        // SAFETY: as above. Luau does nothing with it.
        unsafe { lua_setthreaddata(coroutine, ptr::without_provenance_mut::<c_void>(number)) };
        if let Some(request) = self.open.borrow_mut().get_mut(&number) {
            request.coroutines.insert(coroutine);
        }
    }

    /// # Safety
    /// The coroutine must be alive, or about to be freed.
    unsafe fn leave(&self, coroutine: Coroutine) {
        // SAFETY: as above.
        let number = unsafe { number_of(coroutine) };
        if let Some(request) = self.open.borrow_mut().get_mut(&number) {
            request.coroutines.remove(&coroutine);
        }
    }

    /// Makes one coroutine part of the request of another, if there can be some.
    ///
    /// # Safety
    /// Both must be alive.
    pub unsafe fn share(&self, from: Coroutine, to: Coroutine) {
        if self.has_limit() {
            // SAFETY: as above.
            unsafe { self.join(to, number_of(from)) };
        }
    }
}

/// Whether a script has closed the root, which ends the request.
///
/// # Safety
/// `l` must be alive.
unsafe fn is_closed(l: *mut lua_State, request: &Request) -> bool {
    // SAFETY: as above. The reference keeps the root alive.
    let status = unsafe { lua_costatus(l, request.root) };
    !request.is_late && status == LUA_COFIN
}

pub(crate) enum Stopped {
    Request,
    /// With the reason, which nobody has told yet.
    Background(String),
}

fn too_long(limit: Duration) -> String {
    format!("the request takes longer than its limit of {limit:?}")
}

/// # Safety
/// The coroutine must be alive.
unsafe fn number_of(coroutine: Coroutine) -> Number {
    // SAFETY: as above. In a `Vm`, only this file sets it.
    unsafe { lua_getthreaddata(coroutine) }.addr()
}

/// Luau calls this for each new coroutine, and without a parent for each that it frees.
unsafe extern "C-unwind" fn follow_coroutine(parent: *mut lua_State, coroutine: *mut lua_State) {
    // SAFETY: called by Luau, in a `Vm` that has set this.
    unsafe {
        let requests = &limiter_of(coroutine).requests;
        if parent.is_null() {
            requests.leave(coroutine);
        } else {
            requests.share(parent, coroutine);
        }
    }
}

/// Luau calls this before a coroutine runs, whoever has resumed it.
unsafe extern "C-unwind" fn before_resume(coroutine: *mut lua_State) {
    // SAFETY: called by Luau, in a `Vm` that has set this.
    unsafe {
        let limiter = limiter_of(coroutine);
        // What a closed request has left is background work, from now on.
        if let Some(reference) = limiter.requests.take_closed_of(coroutine) {
            lua_unref(coroutine, reference);
        }
        if limiter.requests.enter(number_of(coroutine)) {
            limiter.watch_requests(coroutine);
        }
    }
}

/// Luau calls this once a coroutine waits or has ended, whoever has resumed it. It is only set with a limit for requests.
unsafe extern "C-unwind" fn after_resume(coroutine: *mut lua_State) {
    // SAFETY: called by Luau with a coroutine that is alive, of a VM with a limiter. Who has resumed the coroutine still has it, so the reference need not keep it.
    unsafe {
        let limiter = limiter_of(coroutine);
        let ended = limiter.requests.end_with(coroutine);
        if let Some(reference) = ended {
            lua_unref(coroutine, reference);
        }
        limiter.requests.close_if_stopped(coroutine);
        if limiter.requests.return_from() {
            limiter.watch_requests(coroutine);
        }
    }
}

/// For a [`Module`](crate::Module) that a host's own Luau files use, such as Lute's server.
///
/// `spawn(f, on_stopped, waited)` runs `f` at once until it waits, as Lute's `task.spawn` does, and returns its coroutine. It is a request then: [`Limits::request`](crate::Limits::request) says how long it may take,
/// with all that it waits for and all coroutines that it makes. If it takes longer, it is stopped, and its coroutines are closed. Then `on_stopped` gets a turn of its own with the
/// reason, a text. The request is over once `f` has returned. What that has left running goes on in the background.
///
/// `waited` is for how many seconds the request has waited already, such as for a VM. It counts as part of its time. Without it, that is 0. Requests start in the order they came: one never has to end before
/// one that has started earlier and is not over. If its time is up already, `f` is never called, and only `on_stopped` is.
///
/// `f` must return nothing. Without a limit, this is `task.spawn(f)`.
pub fn request_functions() -> Vec<Offer> {
    let function = NativeFunction {
        call: spawn_request,
        resume: None,
    };
    // SAFETY: any script may call it.
    unsafe { vec![Offer::without_integers(c"spawn", function)] }
}

unsafe extern "C-unwind" fn spawn_request(l: *mut lua_State) -> c_int {
    const ON_STOPPED: c_int = 2;
    const WAITED: c_int = 3;

    // SAFETY: called by Luau, which gives each call room for a few values.
    unsafe {
        if lua_type(l, 1) != LUA_TFUNCTION || lua_type(l, ON_STOPPED) != LUA_TFUNCTION {
            raise(l, "two functions expected");
        }
        let waited = match lua_type(l, WAITED) {
            LUA_TNONE | LUA_TNIL => Some(Duration::ZERO),
            LUA_TNUMBER => {
                Duration::try_from_secs_f64(lua_tonumberx(l, WAITED, ptr::null_mut())).ok()
            }
            _ => None,
        };
        let Some(waited) = waited else {
            raise(l, "the time waited must be a number of seconds, 0 or more");
        };
        lua_settop(l, ON_STOPPED);
        let limiter = with_tasks(l, |tasks| tasks.limiter.clone());
        let Some(limit) = limiter.requests.limit.get() else {
            lua_settop(l, 1);
            return spawn(l);
        };
        // Before anything is made here, which can take a collection. That is part of the time too.
        let end = Instant::now().checked_add(limit.saturating_sub(waited));
        lua_createtable(l, ON_STOPPED_IN_TABLE, 0);
        let coroutine = lua_newthread(l);
        lua_pushvalue(l, -1);
        lua_rawseti(l, -3, ROOT_IN_TABLE);
        lua_pushvalue(l, ON_STOPPED);
        lua_rawseti(l, -3, ON_STOPPED_IN_TABLE);
        let reference = lua_ref(l, -2);
        lua_xpush(l, coroutine, 1);
        match end {
            Some(end) => {
                let number = limiter.requests.open(end, coroutine, reference);
                limiter.requests.join(coroutine, number);
            }
            // Later than an `Instant` can be, which is never.
            None => {
                lua_unref(l, reference);
            }
        }
        // One whose time is up already never begins. The loop stops it, as it does one that waits.
        if end.is_none_or(|end| Instant::now() < end) {
            resume_with_finalizers(l, coroutine, 0);
        }
        1
    }
}

#[cfg(test)]
mod tests;
