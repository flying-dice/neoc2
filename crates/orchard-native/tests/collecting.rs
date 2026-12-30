//! The objects of `orchard` are collected alike, whether the crate is linked into this program or installed as a native
//! module. In a program of its own, because the allocator counts for the whole process, and one test at a time.

#[path = "../generated/bindings.rs"]
mod bindings;
mod library;

use std::{
    cell::{Cell, RefCell},
    env::consts::DLL_SUFFIX,
    ffi::CString,
    fs,
    mem::ManuallyDrop,
    path::Path,
    ptr,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicIsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
};

use libloading::Library;
use library::folder_with_module;
use luau_vm::{CountingAllocator, Everything, Vm};
use neoc_disk::{Disk, NativeOrigins, StartDirectory};
use neoc_module::interface::{HELD_ENTRY, HeldEntry};
use tempfile::TempDir;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const MB: isize = 1 << 20;

/// Makes and forgets many large baskets, closes one, fails to make some, and keeps some until the end. `held` gives how many
/// MB the one that has the baskets holds.
const SCRIPT: &str = r#"
    local alive = setmetatable({}, { __mode = "k" })
    local fruit, most = string.rep("x", 2 ^ 20), 0
    local function count()
        local count = 0
        for _ in alive do count += 1 end
        return count
    end
    for _ = 1, 300 do
        local basket = orchard.packed("pear")
        basket:put(fruit)
        alive[basket] = true
        most = math.max(most, count())
    end
    report(most)

    local full = orchard.packed("pear")
    for _ = 1, 20 do full:put(fruit) end
    local before = held()
    assert(#full:into_fruits() == 21)
    assert(before - held() > 19, `{before} MB, then {held()}`)

    before = held()
    for _ = 1, 300 do
        assert(not pcall(orchard.packed, "rotten"))
    end
    assert(math.abs(held() - before) < 1, `{before} MB, then {held()}`)

    local kept = {}
    for n = 1, 100 do
        kept[n] = orchard.packed("pear")
        kept[n]:put(fruit)
    end
"#;

thread_local! {
    static MOST: Cell<u32> = const { Cell::new(0) };
    /// The number of the one that has the baskets.
    static HELD: Cell<Option<&'static AtomicIsize>> = const { Cell::new(None) };
    /// To and from the other thread of a test with two.
    static PEER: RefCell<Option<(SyncSender<()>, Receiver<()>)>> = const { RefCell::new(None) };
}

/// Each of two threads waits here for the other. It fails once the other has ended, so that a test that fails does not hang.
fn meet() {
    PEER.with_borrow(|peer| {
        let (to, from) = peer.as_ref().expect("a test with two threads");
        to.send(()).unwrap();
        from.recv().unwrap();
    });
}

/// Runs both on threads of their own, which can [`meet`] and have `library` as their number.
fn on_two_threads(library: &'static AtomicIsize, both: [Box<dyn FnOnce() + Send + '_>; 2]) {
    // With room for one, so that both can send before they receive.
    let (to_one, of_one) = mpsc::sync_channel(1);
    let (to_other, of_other) = mpsc::sync_channel(1);
    let peers = [(to_other, of_one), (to_one, of_other)];
    thread::scope(|scope| {
        for (work, peer) in both.into_iter().zip(peers) {
            scope.spawn(move || {
                HELD.set(Some(library));
                PEER.set(Some(peer));
                work();
            });
        }
    });
}

fn held() -> isize {
    HELD.get().unwrap().load(Ordering::Relaxed)
}

/// The number of the library at this path, which is the one that `neoc` reads if it has loaded it from there.
fn held_by(library: &Path) -> &'static AtomicIsize {
    // SAFETY: it is the library of this package, which is never unloaded, and the symbol is asked for with its type.
    unsafe {
        let library = ManuallyDrop::new(Library::new(library).unwrap());
        let entry = library.get::<HeldEntry>(HELD_ENTRY).unwrap();
        entry().as_ref().unwrap()
    }
}

/// A VM that finds `orchard` in the folder, with what the scripts of these tests call.
fn vm() -> Vm {
    let disk = Disk::new(StartDirectory::of_process(), NativeOrigins::default());
    let mut vm = Vm::new().unwrap();
    vm.add_require(disk, &[bindings::MODULE], Everything)
        .unwrap();
    vm.offer(c"report", |most: u32| MOST.set(most)).unwrap();
    vm.offer(c"held", || held() as f64 / MB as f64).unwrap();
    vm.offer(c"meet", meet).unwrap();
    vm
}

/// Runs the script as the file with this name in the folder, with `orchard` from where `from` says. Gives what it reports.
fn run_in(vm: &mut Vm, folder: &Path, file: &str, from: &str, script: &str) -> u32 {
    let file = folder.join(file);
    let script = format!("local orchard = require(\"{from}\") {script}");
    fs::write(&file, &script).unwrap();
    let disk = Disk::new(StartDirectory::of_process(), NativeOrigins::default());
    let name = disk.name_of_script(&file).unwrap();
    let name = CString::new([b"@", name.as_os_str().as_encoded_bytes()].concat()).unwrap();
    vm.run(&name, script.as_bytes()).unwrap();
    MOST.get()
}

/// Runs the script in a VM of its own, and ends that.
fn run(folder: &Path, from: &str, script: &str) -> u32 {
    run_in(&mut vm(), folder, "main.luau", from, script)
}

fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The native module in a folder of its own, so a library of its own, with its number and that of this program. What is
/// made once, such as the description of the module, is in both already.
struct Installed {
    folder: TempDir,
    library: &'static AtomicIsize,
    at_start: (isize, isize),
}

const NATIVE: &str = "./orchard/native";

impl Installed {
    fn new() -> Self {
        let folder = folder_with_module();
        let path = folder.path().join(format!("orchard/native{DLL_SUFFIX}"));
        let library = held_by(&path);
        HELD.set(Some(library));
        run(folder.path(), NATIVE, "orchard.packed('pear')");
        assert!(ptr::eq(library, held_by(&path)));
        let at_start = (held(), neoc_module::held().load(Ordering::Relaxed));
        Self {
            folder,
            library,
            at_start,
        }
    }

    /// After all VMs of a test have ended. A further one brings the count of this program up to date, and both are back.
    fn assert_back_at_the_start(&self) {
        HELD.set(Some(self.library));
        run(self.folder.path(), NATIVE, "orchard.packed('pear')");
        let (library, program) = self.at_start;
        let left = held() - library;
        assert!(left.abs() < MB, "{left} bytes more in the library");
        let left = neoc_module::held().load(Ordering::Relaxed) - program;
        assert!(left.abs() < MB, "{left} bytes more in this program");
    }
}

#[test]
fn baskets_that_no_script_can_reach_do_not_pile_up() {
    let _alone = alone();
    let folder = folder_with_module();
    let library = folder.path().join(format!("orchard/native{DLL_SUFFIX}"));
    for (from, number) in [
        ("@rust/orchard", neoc_module::held()),
        ("./orchard/native", held_by(&library)),
    ] {
        HELD.set(Some(number));
        // What is made once, such as the description of the module, is there before the start.
        run(folder.path(), from, "orchard.packed('pear')");
        let start = held();
        let most = run(folder.path(), from, SCRIPT);
        println!("{from}: {most} of 300 baskets alive at once");
        assert!(most < 140, "{most} at once with {from}");
        // Each thread adds its last changes late.
        let left = held() - start;
        assert!(left.abs() < MB, "{left} bytes more with {from}");
    }
}

#[test]
fn two_vms_on_two_threads_share_the_library() {
    let _alone = alone();
    let installed = Installed::new();
    let folder = installed.folder.path();
    let work = |file: &'static str| -> Box<dyn FnOnce() + Send + '_> {
        Box::new(move || {
            let left = run_in(
                &mut vm(),
                folder,
                file,
                NATIVE,
                r#"
                local fruit = string.rep("x", 2 ^ 20)
                local alive = setmetatable({}, { __mode = "k" })
                meet()
                for _ = 1, 300 do
                    local closed = orchard.packed("pear")
                    closed:put(fruit)
                    closed:into_fruits()
                    local basket = orchard.packed("pear")
                    basket:put(fruit)
                    alive[basket] = true
                end
                local count = 0
                for _ in alive do count += 1 end
                report(count)

                -- With 20 of each VM, the one number of the library has both.
                local kept = {}
                for n = 1, 20 do
                    kept[n] = orchard.packed("pear")
                    kept[n]:put(fruit)
                end
                meet()
                assert(held() > 39, held())
                meet()
                "#,
            );
            // Each VM sees its own in the count, so it has collected some. How many the other one's leave it depends on the
            // order of the threads, so there is no lower bound that always holds.
            println!("{file}: {left} of 300 baskets alive at the end");
            assert!(left < 300, "{left} left");
        })
    };
    on_two_threads(installed.library, [work("one.luau"), work("other.luau")]);
    installed.assert_back_at_the_start();
}

#[test]
fn a_vm_can_end_while_another_one_allocates() {
    let _alone = alone();
    let installed = Installed::new();
    let folder = installed.folder.path();
    let ends = Box::new(move || {
        let mut vm = vm();
        // About 40 MB, which is below what has a new VM collect, so all are there until its end.
        run_in(
            &mut vm,
            folder,
            "one.luau",
            NATIVE,
            r#"
            local fruit = string.rep("x", 2 ^ 20)
            local kept = {}
            local function leave()
                local basket = orchard.packed("pear")
                basket:put(fruit)
                return basket
            end
            for n = 1, 20 do kept[n] = leave() end
            for _ = 1, 20 do leave() end
            "#,
        );
        meet();
        // The other one is in the middle of its script.
        meet();
        drop(vm);
    });
    let allocates = Box::new(move || {
        let most = run_in(
            &mut vm(),
            folder,
            "other.luau",
            NATIVE,
            r#"
            meet()
            local fruit = string.rep("x", 2 ^ 20)
            local alive = setmetatable({}, { __mode = "k" })
            local kept, most = {}, 0
            for n = 1, 10 do
                kept[n] = orchard.packed("pear")
                kept[n]:put(fruit)
            end
            for n = 1, 600 do
                if n == 100 then meet() end
                local basket = orchard.packed("pear")
                basket:put(fruit)
                alive[basket] = true
                local count = 0
                for _ in alive do count += 1 end
                most = math.max(most, count)
            end
            for _, mine in kept do assert(mine:count() == 2) end
            report(most)
            "#,
        );
        // Only this thread adds to the count while the other VM ends. When this VM collects, the count has its 10 kept
        // baskets, the new one, about 40 MB of the other VM and a few MB of the program. That is below 64 MB, so the next
        // collection is due 64 MB later at most.
        println!("{most} baskets alive at once beside a VM that ends");
        assert!(most < 130, "{most} at once");
    });
    on_two_threads(installed.library, [ends, allocates]);
    installed.assert_back_at_the_start();
}
