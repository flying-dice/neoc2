use crate::{
    interface::{self, DEEPEST_MODULE, List, Text, flag},
    typed::{self, Function},
};

/// The functions that scripts get, by their names, and modules inside this one.
#[derive(Default)]
pub struct Module {
    functions: Vec<interface::Function>,
    modules: Vec<(&'static str, Self)>,
    /// How many modules are in each other inside of this one.
    height: usize,
}

impl Module {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an ordinary Rust function.
    ///
    /// It takes up to 8 arguments: `f64`, `bool`, `&str`, `&[u8]`, whole numbers of up to 64 bits, and [`Data`](crate::Data) for
    /// tables and what can be left out. It returns nothing, one of these, `String`, `Vec<u8>`, a `Vec` of `String` or `Vec<u8>`, an
    /// `Option` of `f64`, `bool`, a text or `Data`, or a `Result` of one of these with an error that implements
    /// [`ErrorCode`](crate::ErrorCode). A `&str` or `&[u8]` that it returns must be borrowed from an argument. A script that passes something else gets an error, as it does for an `Err`, and for a
    /// panic.
    ///
    /// It can run on several threads at once. A closure must name the types of its arguments, and cannot capture anything:
    ///
    /// ```compile_fail
    /// let captured = 1.0;
    /// neoc_module::Module::new().function("get", move || captured);
    /// ```
    ///
    /// A text is only there during the call:
    ///
    /// ```compile_fail
    /// fn keep(text: &'static str) {}
    /// neoc_module::Module::new().function("keep", keep);
    /// ```
    pub fn function<F, Arguments, R>(self, name: &'static str, function: F) -> Self
    where
        F: for<'call> Function<'call, Arguments, R> + Sync + 'static,
    {
        self.function_with_flags(name, function, 0)
    }

    /// As [`Self::function`], for one that can take long, such as a search on several threads or a request to a server.
    ///
    /// `neoc` calls it on another thread. The coroutine that called it waits for the result, and the others of the script go on. The
    /// function is an ordinary one that returns when it is done. It gets copies of its arguments, and can use as many threads
    /// as it likes. For async code, it can start a runtime of its own and block on that.
    ///
    /// A script waits for it before it ends, also if it closes the coroutine. If something stops the script, such as a limit of its host, the
    /// function goes on, and nobody gets the result. If it has not started by then, because all threads are busy, it never does. The end of
    /// `neoc`, such as with `exit`, ends it wherever it is. So write a file under another name first, and rename it when it is complete.
    ///
    /// A metamethod such as `__index` and the function given to `table.sort` or `string.gsub` cannot wait, so a call from there is an error, and the
    /// function does not run. If a module calls it while it loads, `require` fails, but the function and the rest of the module still run.
    ///
    /// ```
    /// # use neoc_module::Module;
    /// fn lines(file: &str) -> Option<f64> {
    ///     let text = std::fs::read_to_string(file).ok()?;
    ///     Some(text.lines().count() as f64)
    /// }
    ///
    /// let module = Module::new().function_on_thread("lines", lines);
    /// ```
    pub fn function_on_thread<F, Arguments, R>(self, name: &'static str, function: F) -> Self
    where
        F: for<'call> Function<'call, Arguments, R> + Sync + 'static,
    {
        self.function_with_flags(name, function, flag::ON_THREAD)
    }

    fn function_with_flags<F, Arguments, R>(
        mut self,
        name: &'static str,
        function: F,
        flags: u32,
    ) -> Self
    where
        F: for<'call> Function<'call, Arguments, R> + Sync + 'static,
    {
        typed::forget_function(function);
        // The function takes any lifetime, so it cannot keep an argument that is only there for a call.
        self.functions.push(interface::Function {
            name: text(name),
            parameters: List::new(<F as Function<'static, Arguments, R>>::PARAMETERS),
            result: <F as Function<'static, Arguments, R>>::RESULT,
            flags,
            call: <F as Function<'static, Arguments, R>>::call,
        });
        self
    }

    /// Adds a module, which scripts get as a table in this one.
    ///
    /// # Panics
    /// If more modules are in each other than `neoc` takes. Without this, a far deeper one would end the process where it is
    /// converted or dropped.
    pub fn module(mut self, name: &'static str, module: Self) -> Self {
        self.height = self.height.max(module.height + 1);
        assert!(
            self.height < DEEPEST_MODULE,
            "more than {DEEPEST_MODULE} modules in each other"
        );
        self.modules.push((name, module));
        self
    }

    /// What it returns is never freed, so this is only for a library that is complete.
    fn into_interface(self, name: &'static str) -> interface::Module {
        let modules = self.modules.into_iter();
        let modules: Vec<_> = modules
            .map(|(name, module)| module.into_interface(name))
            .collect();
        interface::Module {
            name: text(name),
            functions: List::new(self.functions.leak()),
            modules: List::new(modules.leak()),
        }
    }

    /// For [`export`](crate::export). It stays there until the process ends.
    #[doc(hidden)]
    pub fn into_library(self) -> &'static interface::Module {
        Box::leak(Box::new(self.into_interface("")))
    }
}

fn text(text: &'static str) -> Text {
    List::new(text.as_bytes())
}

/// Makes this library a native module: `export!(function)`, with a function that returns the [`Module`]. Once in a library.
#[macro_export]
macro_rules! export {
    ($module:expr) => {
        // The name is `interface::ENTRY`.
        #[unsafe(no_mangle)]
        pub extern "C" fn neoc_module_v1() -> *const $crate::interface::Module {
            static MODULE: ::std::sync::OnceLock<&$crate::interface::Module> =
                ::std::sync::OnceLock::new();
            let module = ::std::panic::catch_unwind(|| {
                *MODULE.get_or_init(|| $crate::Module::into_library(($module)()))
            });
            match module {
                ::std::result::Result::Ok(module) => module,
                // A panic must not leave this function. Rust has printed it, and `neoc` refuses a library without a module.
                ::std::result::Result::Err(panic) => {
                    $crate::drop_panic(panic);
                    ::std::ptr::null()
                }
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An author can have names like those that the macro uses.
    #[allow(dead_code, unused_imports)]
    mod with_names_of_its_own {
        use Status::*;

        enum Status {
            Ok(u32),
            Err(u32),
            Some,
            None,
        }

        crate::export!(crate::Module::new);
    }

    fn nested(depth: usize) -> Module {
        (1..depth).fold(Module::new(), |module, _| {
            Module::new().module("inner", module)
        })
    }

    #[test]
    fn modules_can_be_in_each_other_as_deep_as_neoc_takes_them() {
        assert_eq!(nested(DEEPEST_MODULE).height, DEEPEST_MODULE - 1);
    }

    #[test]
    #[should_panic(expected = "more than 100 modules in each other")]
    fn deeper_modules_are_not_even_made() {
        nested(1_000_000);
    }
}
