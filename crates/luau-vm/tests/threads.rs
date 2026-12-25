//! In a program of its own, because the allocator counts for the whole process.

use std::{
    sync::atomic::{AtomicU32, Ordering},
    thread,
};

use luau_vm::{CountingAllocator, Object, Vm};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

static ALIVE: AtomicU32 = AtomicU32::new(0);
static MOST: AtomicU32 = AtomicU32::new(0);

struct Large(#[expect(dead_code)] Vec<u8>);

impl Drop for Large {
    fn drop(&mut self) {
        ALIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

#[test]
fn what_threads_leave_when_they_end_is_counted() {
    for _ in 0..40_000 {
        // Too little for a thread to add it before it ends. Together it is 140 MB, well above the 64 MB that the
        // collector waits for, or a lost count would not show.
        drop(thread::spawn(|| vec![0_u8; 3500]).join().unwrap());
    }

    let mut vm = Vm::new().unwrap();
    vm.offer(c"make", || {
        MOST.fetch_max(ALIVE.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
        Object::new(Large(Vec::with_capacity(1 << 20)))
    })
    .unwrap();
    vm.run(c"=test", b"for n = 1, 1000 do make() end").unwrap();
    let most = MOST.load(Ordering::Relaxed);
    assert!(most < 200, "{most} at once");
}
