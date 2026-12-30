//! Luau's collector does not see how much memory the Rust values have that scripts hold. So this has Luau collect when what
//! the program and its libraries hold has grown a lot. [`CountingAllocator`](crate::CountingAllocator) counts it.

use std::{
    cell::Cell,
    ffi::c_void,
    ptr,
    sync::{
        OnceLock,
        atomic::{AtomicIsize, Ordering},
    },
};

use luau_sys::*;

use crate::{limits, tags};

/// After how much more memory a collection comes, at least. For less, it would cost more time than the memory is worth.
const LEAST_GROWTH: isize = 64 << 20;

/// A library that says how much it holds, in a list that only grows, so that reading it takes no lock.
struct Library {
    held: &'static AtomicIsize,
    /// How much of `held` is in the count of this program.
    added: AtomicIsize,
    next: OnceLock<Box<Library>>,
}

static LIBRARIES: OnceLock<Box<Library>> = OnceLock::new();

/// Adds what a library holds to what has Luau collect, as [`neoc_module::interface::HeldEntry`] gives it. For all VMs of
/// the process. A number that is here already counts once, so this can be called each time that a library is loaded.
///
/// What the number says is only a hint: a wrong one makes collections come too often or too late.
pub fn count_held_by_library(held: &'static AtomicIsize) {
    let mut place = &LIBRARIES;
    loop {
        let library = place.get_or_init(|| {
            Box::new(Library {
                held,
                added: AtomicIsize::new(0),
                next: OnceLock::new(),
            })
        });
        if ptr::eq(library.held, held) {
            return;
        }
        place = &library.next;
    }
}

/// Brings the count up to date with what libraries hold now. With no library, this costs one load.
#[inline]
fn update_held_by_libraries() {
    if let Some(first) = LIBRARIES.get() {
        update_held_from(first);
    }
}

/// The same for this library and those after it.
fn update_held_from(first: &Library) {
    let mut next = Some(first);
    while let Some(library) = next {
        let now = library.held.load(Ordering::Relaxed);
        if now != library.added.load(Ordering::Relaxed) {
            // With the swap, VMs on several threads add each change once. A library can give any number, so this wraps.
            let before = library.added.swap(now, Ordering::Relaxed);
            neoc_module::held().fetch_add(now.wrapping_sub(before), Ordering::Relaxed);
        }
        next = library.next.get().map(Box::as_ref);
    }
}

/// How many bytes the program and its libraries hold.
#[inline]
fn held() -> isize {
    neoc_module::held().load(Ordering::Relaxed)
}

/// Has Luau drop what no script can reach, if the program holds much more than after the last time.
///
/// # Safety
/// `l` must be running a call, with room for a few values.
#[inline]
pub(crate) unsafe fn collect_if_due(l: *mut lua_State) {
    // A library can have made or freed much since the last time, also without an object of it in the call.
    update_held_by_libraries();
    if held() > LEAST_GROWTH {
        // SAFETY: as above.
        unsafe { collect_if_over_threshold(l) };
    }
}

/// # Safety
/// `l` must be running a call, with room for a few values.
#[cold]
unsafe fn collect_if_over_threshold(l: *mut lua_State) {
    // SAFETY: as above. Luau keeps the threshold in place for as long as the VM is there, and no other thread uses it.
    let threshold = unsafe { &*threshold_of(l) };
    // Much can be gone since the last time without a collection.
    // SAFETY: as above.
    threshold.set(threshold.get().min(unsafe { next_threshold(l) }));
    if held() > threshold.get() {
        // SAFETY: as above. What a function uses is on the stack of its call, so it stays. A full collection raises
        // no error: it only frees and shrinks, and what it drops does not unwind.
        unsafe {
            limits::collect(l);
            // Or else what this has freed in libraries would count towards the next threshold.
            update_held_by_libraries();
            threshold.set(next_threshold(l));
        }
    }
}

/// With more than this, garbage is due for collection.
///
/// # Safety
/// `l` must be alive.
unsafe fn next_threshold(l: *mut lua_State) -> isize {
    // SAFETY: as above.
    let in_luau = unsafe { lua_gc(l, LUA_GCCOUNT, 0) } as isize * 1024;
    let held = held();
    held.saturating_add(held.max(in_luau).max(LEAST_GROWTH))
}

/// The one of this VM. The first call makes it, with the least there can be: no collection has set another one yet.
///
/// # Safety
/// `l` must be running a call, with room for a few values.
unsafe fn threshold_of(l: *mut lua_State) -> *const Cell<isize> {
    // SAFETY: as above. Only this function uses the key, and only for userdata with room for the threshold, which
    // needs no destructor.
    unsafe {
        let is_there = lua_rawgetptagged(
            l,
            LUA_REGISTRYINDEX,
            ptr::null_mut(),
            tags::light::THRESHOLD_KEY,
        ) != LUA_TNIL;
        if !is_there {
            lua_settop(l, -2);
            let memory = lua_newuserdatatagged(l, size_of::<Cell<isize>>(), 0);
            memory.cast::<Cell<isize>>().write(Cell::new(LEAST_GROWTH));
            lua_pushvalue(l, -1);
            lua_rawsetptagged(
                l,
                LUA_REGISTRYINDEX,
                ptr::null_mut::<c_void>(),
                tags::light::THRESHOLD_KEY,
            );
        }
        let memory = lua_touserdata(l, -1);
        lua_settop(l, -2);
        memory.cast()
    }
}
