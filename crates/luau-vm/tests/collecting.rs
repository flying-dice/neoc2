//! In a program of its own, because the allocator counts for the whole process.

use std::cell::Cell;

use luau_vm::{Anything, CountingAllocator, Object, Vm};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// One test, for the same reason.
#[test]
fn large_objects_that_no_script_can_reach_do_not_pile_up() {
    const MB: usize = 1 << 20;
    thread_local! {
        static ALIVE: Cell<usize> = const { Cell::new(0) };
        static MOST: Cell<usize> = const { Cell::new(0) };
    }
    struct Large(Vec<u8>);
    impl Large {
        fn new(bytes: Vec<u8>) -> Object<Self> {
            ALIVE.set(ALIVE.get() + 1);
            MOST.set(MOST.get().max(ALIVE.get()));
            Object::new(Self(bytes))
        }
    }
    impl Drop for Large {
        fn drop(&mut self) {
            ALIVE.set(ALIVE.get() - 1);
        }
    }
    fn elsewhere<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::spawn(work).join().unwrap()
    }

    let new_vm = || {
        let mut vm = Vm::new().unwrap();
        vm.offer(c"make", |size: u32| {
            Large::new(Vec::with_capacity(size as usize * MB))
        })
        .unwrap();
        vm.offer(c"grow", |large: &mut Large, size: u32| {
            large.0 = Vec::with_capacity(size as usize * MB);
        })
        .unwrap();
        vm.offer(c"take", |_: Object<Large>| {}).unwrap();
        vm.offer(c"drop", |_: Anything| {}).unwrap();
        vm.offer(c"alive", || ALIVE.get() as u32).unwrap();
        vm.offer(c"received", || {
            Large::new(elsewhere(|| Vec::with_capacity(MB)))
        })
        .unwrap();
        vm.offer(c"send", || {
            let bytes = Vec::<u8>::with_capacity(64 * MB);
            elsewhere(move || drop(bytes));
        })
        .unwrap();
        vm.offer(c"too_much", || {
            Vec::<u8>::new().try_reserve(1 << 62).is_err()
        })
        .unwrap();
        vm
    };
    let sources = [
        ("nothing special", "for n = 1, 2000 do make(1) end"),
        (
            "values that grow later, as a map does",
            "for n = 1, 2000 do grow(make(0), 1) end",
        ),
        (
            "values that all grow after they were made",
            "for n = 1, 40 do
                local all = {}
                for n = 1, 50 do all[n] = make(0) end
                for n = 1, 50 do grow(all[n], 1) all[n] = nil end
            end",
        ),
        (
            "memory that another thread asked for",
            "for n = 1, 2000 do received() end",
        ),
        (
            "memory that another thread asked for and this one gave back before",
            "for n = 1, 2000 do take(received()) end for n = 1, 2000 do make(1) end",
        ),
        (
            "memory that another thread gave back before",
            "for n = 1, 100 do send() end for n = 1, 2000 do make(1) end",
        ),
        (
            "an allocation that failed",
            "assert(too_much()) for n = 1, 2000 do make(1) end",
        ),
        (
            "a threshold from a large value that is gone",
            "take(make(400)) for n = 1, 2000 do make(1) end",
        ),
    ];
    for (what, source) in sources {
        MOST.set(0);
        new_vm().run(c"=test", source.as_bytes()).unwrap();
        assert!(MOST.get() < 140, "{} at once with {what}", MOST.get());
    }

    // A function that takes any object does not know whether it has something to drop, so it collects first if that is due.
    // The 100 MB are above the 64 MB of a new VM.
    for function in ["take", "drop"] {
        let source = format!(
            "local function leave(size) grow(make(0), size) end
            local small = make(0)
            leave(100)
            {function}(small)
            assert(alive() == 0, alive())"
        );
        new_vm().run(c"=test", source.as_bytes()).unwrap();
    }

    // A new VM collects for the first time once the program holds 64 MB, and not 64 MB later.
    MOST.set(0);
    new_vm()
        .run(c"=test", b"for n = 1, 100 do make(1) end")
        .unwrap();
    assert!(MOST.get() < 80, "{} at once in a new VM", MOST.get());

    // Another VM of the thread collects only its own, and does not keep this one from doing so.
    let (mut one, mut other) = (new_vm(), new_vm());
    other.offer(c"small", || Object::new(0_u8)).unwrap();
    MOST.set(0);
    for _ in 0..500 {
        one.run(c"=one", b"grow(make(0), 64)").unwrap();
        other.run(c"=other", b"small()").unwrap();
    }
    assert!(MOST.get() < 20, "{} at once", MOST.get());
}
