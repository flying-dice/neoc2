//! What native libraries say that they hold, and the collections that come of it. In a program of its own, because the count
//! is for the whole process. It has no `CountingAllocator`, so the count is only what the libraries of these tests say, and
//! their large objects cost no real memory.

use std::{
    cell::RefCell,
    io,
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicIsize, AtomicU32, Ordering},
    },
};

use luau_vm::{Everything, Files, Limits, NativeLibrary, NativeModule, Vm, count_held_by_library};
use neoc_module::{Coded, Methods, Module, Object, ScriptObject, interface::v2};

const MB: isize = 1 << 20;

/// What a library of these tests says and counts.
struct Counts {
    held: AtomicIsize,
    made: AtomicU32,
    freed: AtomicU32,
    /// Of those that `make_for_other` made.
    made_for_other: AtomicU32,
    freed_for_other: AtomicU32,
    /// The most that were there at once.
    most: AtomicU32,
}

impl Counts {
    const fn new() -> Self {
        Self {
            held: AtomicIsize::new(0),
            made: AtomicU32::new(0),
            freed: AtomicU32::new(0),
            made_for_other: AtomicU32::new(0),
            freed_for_other: AtomicU32::new(0),
            most: AtomicU32::new(0),
        }
    }

    fn held(&self) -> isize {
        self.held.load(Ordering::Relaxed)
    }

    fn made(&self) -> u32 {
        self.made.load(Ordering::Relaxed)
    }

    fn freed(&self) -> u32 {
        self.freed.load(Ordering::Relaxed)
    }

    fn alive(&self) -> u32 {
        self.made() - self.freed()
    }

    fn most(&self) -> u32 {
        self.most.load(Ordering::Relaxed)
    }
}

struct Large {
    counts: &'static Counts,
    /// In MB.
    size: u32,
    is_for_other: bool,
}

impl Large {
    fn new(counts: &'static Counts, size: u32, is_for_other: bool) -> Object<Self> {
        counts.held.fetch_add(size as isize * MB, Ordering::Relaxed);
        counts.made.fetch_add(1, Ordering::Relaxed);
        if is_for_other {
            counts.made_for_other.fetch_add(1, Ordering::Relaxed);
        }
        counts.most.fetch_max(counts.alive(), Ordering::Relaxed);
        Object::new(Self {
            counts,
            size,
            is_for_other,
        })
    }

    fn grow(&mut self, more: u32) {
        self.size += more;
        self.counts
            .held
            .fetch_add(more as isize * MB, Ordering::Relaxed);
    }

    fn size(&self) -> u32 {
        self.size
    }
}

impl Drop for Large {
    fn drop(&mut self) {
        // A test can set the number to anything, so this wraps, as atomics do.
        self.counts
            .held
            .fetch_sub(self.size as isize * MB, Ordering::Relaxed);
        self.counts.freed.fetch_add(1, Ordering::Relaxed);
        if self.is_for_other {
            self.counts.freed_for_other.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl ScriptObject for Large {
    const NAME: &'static str = "Large";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods.add("grow", Self::grow).add("size", Self::size)
    }
}

fn close(_: Object<Large>) {}

/// Adds to the number and takes it back, as a construction that fails halfway does.
fn fail(counts: &'static Counts, size: u32) -> Result<Object<Large>, Coded> {
    let bytes = size as isize * MB;
    counts.held.fetch_add(bytes, Ordering::Relaxed);
    counts.held.fetch_sub(bytes, Ordering::Relaxed);
    Err(Coded::new(&io::Error::other("rotten"), "rotten"))
}

/// A library of its own, with its counts. To be used once in each test.
macro_rules! library {
    () => {{
        static COUNTS: Counts = Counts::new();
        let libraries = Module::new()
            .function("make", |size: u32| Large::new(&COUNTS, size, false))
            .function("make_for_other", |size: u32| {
                Large::new(&COUNTS, size, true)
            })
            .function("fail", |size: u32| fail(&COUNTS, size))
            .function("close", close)
            .function("freed", || COUNTS.freed())
            .into_libraries();
        (libraries.v2, &COUNTS)
    }};
}

/// Every file is this module, and none has a content.
struct Shelf(&'static v2::Library);

impl Files for Shelf {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(Path::new("/shelf").join(name))
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.to_owned()
    }

    fn real_path(&self, file: &Path) -> Option<PathBuf> {
        (file == Path::new("/shelf/native.luau")).then(|| file.to_owned())
    }

    fn is_directory(&self, path: &Path) -> bool {
        path == Path::new("/shelf")
    }

    fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
        unreachable!("the library takes the place of the file")
    }

    fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
        Ok(Some(NativeLibrary {
            path: file.with_extension("so"),
            module_to_allow: "shelf".to_owned(),
            origin: "shelf/native.luau".to_owned(),
        }))
    }

    fn load_native(&self, _: &Path) -> Result<NativeModule, String> {
        // SAFETY: `neoc-module` has made it, and it is there until the process ends.
        unsafe { NativeModule::new_v2(self.0) }
    }

    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
}

/// The count is for the whole process, so one test runs at a time. Each leaves its libraries with nothing.
fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What `neoc` has in its count, which is what it has seen of the libraries.
fn seen() -> isize {
    neoc_module::held().load(Ordering::Relaxed)
}

fn vm_with(library: &'static v2::Library) -> Vm {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Shelf(library), &[], Everything).unwrap();
    vm.offer(c"seen", || (seen() / MB) as f64).unwrap();
    vm
}

fn run(vm: &mut Vm, script: &str) -> Result<(), luau_vm::Error> {
    let script = format!("local native = require(\"./native\") {script}");
    vm.run(c"@main.luau", script.as_bytes())
}

/// Runs the script in a VM of its own, after which so many objects are left that hold so many MB. Then ends that VM, which
/// frees everything once and brings the number back to its start.
fn run_to_the_end(
    library: &'static v2::Library,
    counts: &'static Counts,
    script: &str,
    (alive, held): (u32, isize),
) {
    let mut vm = vm_with(library);
    run(&mut vm, script).unwrap();
    assert_eq!((counts.alive(), counts.held()), (alive, held * MB));
    drop(vm);
    assert_eq!((counts.freed(), counts.held()), (counts.made(), 0));
}

const FORGET: &str = "for _ = 1, 300 do native.make(1) end";

#[test]
fn forgotten_objects_do_not_pile_up() {
    let _alone = alone();
    let (library, counts) = library!();
    count_held_by_library(&counts.held);
    let mut vm = vm_with(library);
    run(&mut vm, FORGET).unwrap();
    assert_eq!(counts.made(), 300);
    assert!(counts.most() <= 66, "{} at once", counts.most());
    assert!(counts.alive() <= 66, "{} left", counts.alive());
    assert_eq!(counts.held(), counts.alive() as isize * MB);
    drop(vm);
    assert_eq!(counts.freed(), 300);
    assert_eq!(counts.held(), 0);
}

#[test]
fn a_library_that_does_not_say_what_it_holds_is_as_before() {
    let _alone = alone();
    let (library, counts) = library!();
    let mut vm = vm_with(library);
    run(&mut vm, FORGET).unwrap();
    assert_eq!(counts.freed(), 0);
    assert_eq!(counts.held(), 300 * MB);
    drop(vm);
    assert_eq!(counts.freed(), 300);
    assert_eq!(counts.held(), 0);
}

#[test]
fn a_closed_object_is_out_of_the_count_without_a_collection() {
    let _alone = alone();
    let (library, counts) = library!();
    count_held_by_library(&counts.held);
    run_to_the_end(
        library,
        counts,
        // The first one collects, as a new VM has 64 MB, so the next collection is due at 200 MB.
        "local kept = native.make(100)
        assert(seen() == 100, seen())
        local function leave() native.make(0) end
        leave()
        native.close(kept)
        assert(native.freed() == 1)
        leave()
        assert(seen() == 0, seen())
        assert(native.freed() == 1, native.freed())",
        (2, 0),
    );
}

#[test]
fn objects_that_grow_are_seen_at_the_next_call_with_one() {
    let _alone = alone();
    let (library, counts) = library!();
    count_held_by_library(&counts.held);
    let mut vm = vm_with(library);
    run(&mut vm, "for _ = 1, 300 do native.make(0):grow(1) end").unwrap();
    assert!(counts.most() <= 66, "{} at once", counts.most());
    assert_eq!(counts.held(), counts.alive() as isize * MB);
    drop(vm);
    assert_eq!((counts.freed(), counts.held()), (300, 0));

    // A function that gets an object collects first, if that is due.
    let (library, counts) = library!();
    count_held_by_library(&counts.held);
    run_to_the_end(
        library,
        counts,
        "local small = native.make(0)
        local function leave() native.make(0):grow(200) end
        leave()
        assert(native.freed() == 0)
        small:size()
        assert(native.freed() == 1, native.freed())
        -- What that has freed does not count towards the next threshold, which is at 64 MB again.
        local function leave_less() native.make(0):grow(100) end
        leave_less()
        small:size()
        assert(native.freed() == 2, native.freed())",
        (1, 0),
    );
}

#[test]
fn what_a_function_makes_is_seen_before_its_object_has_a_handle() {
    let _alone = alone();
    let (library, counts) = library!();
    count_held_by_library(&counts.held);
    run_to_the_end(
        library,
        counts,
        "local function leave() native.make(0) end
        leave()
        local large = native.make(100)
        assert(native.freed() == 1, native.freed())",
        (1, 100),
    );
}

#[test]
fn a_construction_that_fails_leaves_nothing() {
    let _alone = alone();
    let (library, counts) = library!();
    count_held_by_library(&counts.held);
    run_to_the_end(
        library,
        counts,
        "local small = native.make(0)
        for _ = 1, 100 do
            local is_made, problem = pcall(native.fail, 100)
            assert(not is_made and problem.code == 'rotten', tostring(problem))
        end
        small:size()
        assert(seen() == 0, seen())
        assert(native.freed() == 0)",
        (1, 0),
    );
    assert_eq!(counts.made(), 1);
}

#[test]
fn each_vm_collects_only_its_own_objects() {
    let _alone = alone();
    let (library, counts) = library!();
    count_held_by_library(&counts.held);
    thread_local!(static OTHER: RefCell<Option<Vm>> = const { RefCell::new(None) });
    OTHER.set(Some(vm_with(library)));
    let mut vm = vm_with(library);
    vm.offer(c"in_the_other", || {
        OTHER.with_borrow_mut(|other| {
            let script = "local kept = native.make_for_other(1)
                for _ = 1, 300 do native.make_for_other(1) end
                assert(kept:size() == 1)";
            run(other.as_mut().unwrap(), script).unwrap();
        });
    })
    .unwrap();
    run(
        &mut vm,
        "local kept = native.make(10)
        local function leave() native.make(0) end
        leave()
        in_the_other()
        -- The other has collected, but neither what this one keeps nor what it has forgotten.
        assert(kept:size() == 10)",
    )
    .unwrap();
    let freed_for_other = || counts.freed_for_other.load(Ordering::Relaxed);
    assert!(freed_for_other() >= 200, "{}", freed_for_other());
    assert_eq!(counts.freed(), freed_for_other());
    let of_other = counts.made_for_other.load(Ordering::Relaxed);
    let left_of_other = of_other - freed_for_other();

    drop(vm);
    assert_eq!(counts.freed(), freed_for_other() + 2);
    assert_eq!(counts.held(), left_of_other as isize * MB);
    let mut other = OTHER.take().unwrap();
    run(&mut other, "assert(native.make_for_other(1):size() == 1)").unwrap();
    drop(other);
    assert_eq!(counts.freed(), counts.made());
    assert_eq!(counts.held(), 0);
}

#[test]
fn a_library_counts_once() {
    let _alone = alone();
    let (library, counts) = library!();
    count_held_by_library(&counts.held);
    count_held_by_library(&counts.held);
    run_to_the_end(
        library,
        counts,
        "local kept = native.make(10)
        assert(seen() == 10, seen())",
        (1, 10),
    );
}

#[test]
fn the_memory_limit_does_not_count_what_libraries_hold() {
    let _alone = alone();
    let (library, counts) = library!();
    count_held_by_library(&counts.held);
    let mut vm = vm_with(library);
    vm.limit(Limits {
        memory: Some(16 << 20),
        ..Limits::default()
    });
    run(
        &mut vm,
        "local all = {}
        for n = 1, 200 do all[n] = native.make(1) end
        assert(seen() == 200, seen())",
    )
    .unwrap();
    assert_eq!((counts.freed(), counts.held()), (0, 200 * MB));
    let error = run(&mut vm, "local all = string.rep('x', 200 * 2 ^ 20)").unwrap_err();
    assert!(error.to_string().contains("memory"), "{error}");
    drop(vm);
    assert_eq!((counts.freed(), counts.held()), (200, 0));
}

#[test]
fn any_number_is_no_more_than_a_hint() {
    let _alone = alone();
    let (library, counts) = library!();
    let (other, other_counts) = library!();
    count_held_by_library(&counts.held);
    count_held_by_library(&other_counts.held);
    let mut vm = vm_with(library);
    let mut second = vm_with(other);
    // Luau has no numbers this large, so the test sets them.
    for number in [isize::MAX, isize::MIN, -1, 0, isize::MIN, isize::MAX] {
        counts.held.store(number, Ordering::Relaxed);
        other_counts.held.store(number, Ordering::Relaxed);
        for vm in [&mut vm, &mut second] {
            run(vm, "for _ = 1, 3 do native.make(1):grow(1) end").unwrap();
        }
    }
    drop((vm, second));
    for counts in [counts, other_counts] {
        assert_eq!(counts.freed(), counts.made());
        counts.held.store(0, Ordering::Relaxed);
    }
    // The count is right again once it has seen that.
    run(&mut vm_with(library), "native.make(0)").unwrap();
    assert_eq!(seen(), 0);
}
