//! How much memory the Rust values have that scripts hold, which Luau's collector does not see.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

use luau_sys::*;

/// Rust's own allocator, which also counts what each thread holds. A program that gives scripts
/// [objects](crate::Object) needs it:
///
/// ```
/// #[global_allocator]
/// static ALLOCATOR: luau_vm::CountingAllocator = luau_vm::CountingAllocator;
/// ```
///
/// When a thread holds twice as much as after the last collection, and at least 64 MB more, the next new object has
/// Luau collect all garbage first. What Luau itself holds does not count here, since its collector knows that.
///
/// Memory counts for the thread that asked for it, until any thread gives it back, so one that only gives back what
/// others asked for collects too late.
pub struct CountingAllocator;

thread_local! {
    /// How many bytes this thread asked for, less those that it gave back. Below zero if others asked for them.
    static HELD: Cell<isize> = const { Cell::new(0) };
    /// With more than this, garbage is due for collection.
    static COLLECT_ABOVE: Cell<isize> = const { Cell::new(LEAST_GARBAGE) };
}

/// To collect for less would cost more time than the memory is worth.
const LEAST_GARBAGE: isize = 64 << 20;

fn count(change: isize) {
    // Nothing to initialise and nothing to drop, so this needs no memory, and works while a thread ends.
    HELD.set(HELD.get().wrapping_add(change));
}

/// Rust has no larger allocation than `isize::MAX`.
fn size_of(layout: Layout) -> isize {
    layout.size().cast_signed()
}

// SAFETY: `System` does all the work, and to count neither panics nor asks for memory.
unsafe impl GlobalAlloc for CountingAllocator {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(size_of(layout));
        // SAFETY: the caller keeps the rules of the same method.
        unsafe { System.alloc(layout) }
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(size_of(layout));
        // SAFETY: as above.
        unsafe { System.alloc_zeroed(layout) }
    }

    #[inline]
    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        count(-size_of(layout));
        // SAFETY: as above.
        unsafe { System.dealloc(memory, layout) }
    }

    #[inline]
    unsafe fn realloc(&self, memory: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size.cast_signed().wrapping_sub(size_of(layout)));
        // SAFETY: as above.
        unsafe { System.realloc(memory, layout, new_size) }
    }
}

/// Has Luau drop what no script can reach, if this thread holds much more than after the last time.
///
/// # Safety
/// `l` must be running a call.
#[inline]
pub(crate) unsafe fn collect_if_due(l: *mut lua_State) {
    if HELD.get() > COLLECT_ABOVE.get() {
        // SAFETY: as above.
        unsafe { collect(l) };
    }
}

/// # Safety
/// `l` must be running a call.
#[cold]
unsafe fn collect(l: *mut lua_State) {
    // SAFETY: as above. What a function uses is on the stack of its call, so it stays. No destructor unwinds.
    unsafe { lua_gc(l, LUA_GCCOLLECT, 0) };
    let held = HELD.get();
    COLLECT_ABOVE.set(held.saturating_add(held.max(LEAST_GARBAGE)));
}
