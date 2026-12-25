//! How much memory the Rust values have that scripts hold, and how much Luau's own tools take. Luau's collector sees neither.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicIsize, Ordering},
};

use luau_sys::*;

use crate::{limits, tags};

/// Rust's own allocator, which also counts what the program holds. One that gives scripts
/// [objects](crate::Object) needs it:
///
/// ```
/// #[global_allocator]
/// static ALLOCATOR: luau_vm::CountingAllocator = luau_vm::CountingAllocator;
/// ```
///
/// When the program holds twice as much as after the last collection of a VM, and at least 64 MB more, the next call
/// there that makes an object, or uses one whose type has something to drop, has Luau collect all garbage first. In a new VM, it
/// is when the program holds 64 MB. If the program gives back memory by itself, less than before is enough for the next one.
///
/// The count is that of the whole program, but for the last few kilobytes of each thread. Each VM compares it with a
/// threshold of its own, and collects only its own garbage. What Luau itself holds does not count, since its collector knows that. But the more it holds, the longer a
/// collection takes. So a VM whose own values take more than the 64 MB, and more than the program held after the last
/// collection, waits until the program holds that much more.
pub struct CountingAllocator;

/// How many bytes the program asked for, less those that it gave back.
static HELD: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    /// So that threads seldom wait for each other. Rust lets an allocator use it: what it needs itself comes from
    /// `System`.
    static CHANGE: Uncounted = const { Uncounted(Cell::new(0)) };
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
/// After how much more memory a collection comes, at least. For less, it would cost more time than the memory is worth.
const LEAST_GROWTH: isize = 64 << 20;

#[inline]
fn count(change: isize) {
    let access = CHANGE.try_with(|Uncounted(uncounted)| {
        let change = uncounted.get() + change;
        if change.unsigned_abs() > MOST_UNCOUNTED.unsigned_abs() {
            uncounted.set(0);
            HELD.fetch_add(change, Ordering::Relaxed);
        } else {
            uncounted.set(change);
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

/// Has Luau drop what no script can reach, if the program holds much more than after the last time.
///
/// # Safety
/// `l` must be running a call, with room for a few values.
#[inline]
pub(crate) unsafe fn collect_if_due(l: *mut lua_State) {
    if HELD.load(Ordering::Relaxed) > LEAST_GROWTH {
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
    if HELD.load(Ordering::Relaxed) > threshold.get() {
        // SAFETY: as above. What a function uses is on the stack of its call, so it stays. A full collection raises
        // no error: it only frees and shrinks, and what it drops does not unwind.
        unsafe {
            limits::collect(l);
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
    let held = HELD.load(Ordering::Relaxed);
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
        let is_there =
            lua_rawgetptagged(l, LUA_REGISTRYINDEX, ptr::null_mut(), tags::THRESHOLD_KEY)
                != LUA_TNIL;
        if !is_there {
            lua_settop(l, -2);
            let memory = lua_newuserdatatagged(l, size_of::<Cell<isize>>(), 0);
            memory.cast::<Cell<isize>>().write(Cell::new(LEAST_GROWTH));
            lua_pushvalue(l, -1);
            lua_rawsetptagged(
                l,
                LUA_REGISTRYINDEX,
                ptr::null_mut::<c_void>(),
                tags::THRESHOLD_KEY,
            );
        }
        let memory = lua_touserdata(l, -1);
        lua_settop(l, -2);
        memory.cast()
    }
}

thread_local! {
    /// How much more Luau's parser, compiler and type checker may take for the scripts of this thread, so that a source cannot fill the
    /// memory of the computer. It is enough for an ordinary source of 16 MB.
    pub(crate) static LEFT_FOR_TOOLS: Cell<usize> = const { Cell::new(1 << 30) };
}

/// Counts what they take, also for the [limit](crate::Limits::memory) of the script. With too little left, a script gets
/// the error "not enough memory".
pub(crate) const MEMORY_FOR_TOOLS: lute_NativeMemory = {
    unsafe extern "C" fn take(l: *mut lua_State, size: usize) -> bool {
        let Some(left) = LEFT_FOR_TOOLS.get().checked_sub(size) else {
            return false;
        };
        // SAFETY: only a tool that a script has called asks for it.
        let allowed = unsafe { limits::take(l, size) };
        if allowed {
            LEFT_FOR_TOOLS.set(left);
        }
        allowed
    }

    unsafe extern "C" fn give_back(l: *mut lua_State, size: usize) {
        // SAFETY: as above, and it is what `take` has counted.
        unsafe { limits::give_back(l, size) };
        LEFT_FOR_TOOLS.set(LEFT_FOR_TOOLS.get() + size);
    }

    lute_NativeMemory { take, give_back }
};
