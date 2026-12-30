//! Counts the bytes that a program or library holds, for `neoc` to know when to collect garbage.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::atomic::{AtomicIsize, Ordering},
};

/// Rust's own allocator, which also counts what is held.
///
/// Luau's collector sees only a small handle for each [`Object`](crate::Object), so `neoc` could let forgotten ones pile up.
/// A library with this allocator says how much it holds, and `neoc` collects in time:
///
/// ```
/// #[global_allocator]
/// static ALLOCATOR: neoc_module::CountingAllocator = neoc_module::CountingAllocator;
/// ```
///
/// Put it into the `cdylib` itself, and not into a crate that others link too: a program has one global allocator. Without
/// it the number stays 0, but for what [`hold_elsewhere`] adds. What C code or a memory map holds is not seen, so add that
/// with [`hold_elsewhere`].
///
/// The number only says when to collect. It is no limit, and no script is stopped for it.
pub struct CountingAllocator;

/// How many bytes were asked for, less those that were given back. Each program and library has its own.
static HELD: AtomicIsize = AtomicIsize::new(0);

/// The number of this program or library. It is behind by the last few kilobytes of each thread.
#[doc(hidden)]
pub fn held() -> &'static AtomicIsize {
    &HELD
}

/// Adds bytes that [`CountingAllocator`] does not see, such as those of C code or a memory map. Give them back with the same
/// number below zero.
///
/// ```
/// neoc_module::hold_elsewhere(1 << 20);
/// // The memory is unmapped.
/// neoc_module::hold_elsewhere(-(1 << 20));
/// ```
pub fn hold_elsewhere(change: isize) {
    HELD.fetch_add(change, Ordering::Relaxed);
}

thread_local! {
    /// So that threads seldom wait for each other. Rust lets an allocator use it: what it needs itself comes from
    /// `System`.
    static UNCOUNTED: Uncounted = const { Uncounted(Cell::new(0)) };
}

/// What a thread has not added to `HELD` yet.
struct Uncounted(Cell<isize>);

impl Drop for Uncounted {
    fn drop(&mut self) {
        HELD.fetch_add(self.0.get(), Ordering::Relaxed);
    }
}

/// A thread adds its changes when they are more than this.
const MOST_UNCOUNTED: isize = 4 << 10;

#[inline]
fn count(change: isize) {
    let access = UNCOUNTED.try_with(|Uncounted(uncounted)| {
        let pending = uncounted.get() + change;
        if pending.unsigned_abs() > MOST_UNCOUNTED.unsigned_abs() {
            uncounted.set(0);
            HELD.fetch_add(pending, Ordering::Relaxed);
        } else {
            uncounted.set(pending);
        }
    });
    // At its end, a thread can still ask for memory after it added its last changes.
    if access.is_err() {
        HELD.fetch_add(change, Ordering::Relaxed);
    }
}

/// Rust has no larger allocation than `isize::MAX`.
fn bytes_of(layout: Layout) -> isize {
    layout.size().cast_signed()
}

// SAFETY: `System` does all the work, and to count neither panics nor asks for memory. The sum in `count` cannot
// overflow, because it only has what the system could give.
unsafe impl GlobalAlloc for CountingAllocator {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller keeps the rules of the same method.
        let memory = unsafe { System.alloc(layout) };
        if !memory.is_null() {
            count(bytes_of(layout));
        }
        memory
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as above.
        let memory = unsafe { System.alloc_zeroed(layout) };
        if !memory.is_null() {
            count(bytes_of(layout));
        }
        memory
    }

    #[inline]
    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        count(-bytes_of(layout));
        // SAFETY: as above.
        unsafe { System.dealloc(memory, layout) }
    }

    #[inline]
    unsafe fn realloc(&self, memory: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: as above.
        let memory = unsafe { System.realloc(memory, layout, new_size) };
        if !memory.is_null() {
            count(new_size.cast_signed() - bytes_of(layout));
        }
        memory
    }
}
