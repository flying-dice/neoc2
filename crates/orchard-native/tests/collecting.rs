//! The objects of `orchard` are collected alike, whether the crate is linked into this program or installed as a native
//! module. In a program of its own, because the allocator counts for the whole process.

#[path = "../generated/bindings.rs"]
mod bindings;
mod library;

use std::{
    cell::Cell,
    env::consts::DLL_SUFFIX,
    ffi::CString,
    fs,
    mem::ManuallyDrop,
    path::Path,
    sync::atomic::{AtomicIsize, Ordering},
};

use libloading::Library;
use library::folder_with_module;
use luau_vm::{CountingAllocator, Everything, Vm};
use neoc_disk::{Disk, NativeOrigins, StartDirectory};
use neoc_module::interface::{HELD_ENTRY, HeldEntry};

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

/// Runs the script in a VM of its own, which finds `orchard` there, and ends that. Gives the most baskets that were there at
/// once.
fn run(folder: &Path, from: &str, script: &str) -> u32 {
    let file = folder.join("main.luau");
    let script = format!("local orchard = require(\"{from}\") {script}");
    fs::write(&file, &script).unwrap();
    let disk = Disk::new(StartDirectory::of_process(), NativeOrigins::default());
    let name = disk.name_of_script(&file).unwrap();
    let name = CString::new([b"@", name.as_os_str().as_encoded_bytes()].concat()).unwrap();
    let mut vm = Vm::new().unwrap();
    vm.add_require(disk, &[bindings::MODULE], Everything)
        .unwrap();
    vm.offer(c"report", |most: u32| MOST.set(most)).unwrap();
    vm.offer(c"held", || held() as f64 / MB as f64).unwrap();
    vm.run(&name, script.as_bytes()).unwrap();
    MOST.get()
}

#[test]
fn baskets_that_no_script_can_reach_do_not_pile_up() {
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
