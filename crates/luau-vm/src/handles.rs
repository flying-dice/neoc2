//! Objects for a host's library that is written in Luau, with a metatable of the library's own.

use crate::{limits, state::c_function, vm::Offer};

/// For a [`Module`](crate::Module).
///
/// - `with_metatable(object, metatable)` gives an [`Object`](crate::Object) another metatable than all others of its type have, and returns it. Then
///   `typeof` gives the `__type` of that, and what the object can do is only what the metatable says. It is still the same object for the functions that
///   take one, and is dropped as soon as Luau collects it.
/// - `new(metatable)` gives a new userdata with nothing in it. Unlike for those of Luau's `newproxy`, `typeof` gives the `__type` of the metatable.
pub fn handle_functions() -> Vec<Offer> {
    // SAFETY: `c_function` makes one that is sound to call from any script.
    let offer = |name, function| unsafe { Offer::without_integers(name, function) };
    vec![
        offer(
            c"with_metatable",
            c_function(|state| {
                if !state.is_object(1) {
                    state.refuse_type(1, c"object");
                }
                if !state.is_table(2) {
                    state.refuse_type(2, c"table");
                }
                state.return_object_with_metatable(1, 2)
            }),
        ),
        offer(
            c"new",
            c_function(|state| {
                if !state.is_table(1) {
                    state.refuse_type(1, c"table");
                }
                state.return_empty_userdata(1)
            }),
        ),
    ]
}

/// For a [`Module`](crate::Module) of a host whose objects have a limit of their own, which Luau's collector does not know.
///
/// `collect()` has Luau collect all garbage now. It takes the longer the more the VM holds, so a script of others should not get it.
pub fn garbage_functions() -> Vec<Offer> {
    let collect = c_function(|state| {
        // SAFETY: the call is running, in a `Vm`.
        unsafe { limits::collect(state.as_raw()) };
        state.return_nothing()
    });
    // SAFETY: `c_function` makes one that is sound to call from any script.
    unsafe { vec![Offer::without_integers(c"collect", collect)] }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::Cell,
        io,
        path::{Path, PathBuf},
    };

    use crate::{Everything, Files, Module, Object, Vm};

    use super::*;

    struct NoFiles;

    impl Files for NoFiles {
        fn locate(&self, name: &Path) -> Option<PathBuf> {
            Some(name.into())
        }

        fn name(&self, file: &Path) -> PathBuf {
            file.into()
        }

        fn real_path(&self, _: &Path) -> Option<PathBuf> {
            None
        }

        fn is_directory(&self, _: &Path) -> bool {
            false
        }

        fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
            Err(io::ErrorKind::NotFound.into())
        }

        fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
            None
        }
    }

    const GARBAGE: Module = Module {
        name: c"@test/garbage",
        functions: garbage_functions,
        methods_of: None,
        modules: Vec::new,
        refused: Vec::new,
    };

    #[test]
    fn garbage_is_gone_after_a_collection() {
        thread_local! {
            static DROPPED: Cell<u32> = const { Cell::new(0) };
        }
        struct Counted;
        impl Drop for Counted {
            fn drop(&mut self) {
                DROPPED.set(DROPPED.get() + 1);
            }
        }

        let mut vm = Vm::new().unwrap();
        vm.offer(c"object", || Object::new(Counted)).unwrap();
        vm.offer(c"dropped", || DROPPED.get()).unwrap();
        vm.add_require(NoFiles, &[GARBAGE], Everything).unwrap();
        // The last one can still be on the stack.
        let source = b"local kept = object()
            for _ = 1, 100 do object() end
            require('@test/garbage').collect()
            assert(dropped() >= 99 and dropped() <= 100 and kept, dropped())";
        vm.run(c"@test", source).unwrap();
    }
}
