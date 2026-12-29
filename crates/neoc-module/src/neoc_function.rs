/// Makes [`NeocFunction`], so that each function and its name are written once.
macro_rules! neoc_functions {
    ($($(#[$doc:meta])* $variant:ident = $name:literal,)*) => {
        /// A function of `neoc` that a module can have in its tables, with [`Module::from_neoc`](crate::Module::from_neoc). The script
        /// gets `neoc`'s own, as neoc's own modules offer it, so the library calls neither `neoc` nor Luau. What one does under its name
        /// never changes.
        ///
        /// A function that waits lets the other tasks of the script go on. Like any such one it cannot be called where Luau cannot
        /// yield, such as in a metamethod or in the function given to `table.sort`.
        #[non_exhaustive]
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum NeocFunction {
            $($(#[$doc])* $variant,)*
        }

        impl NeocFunction {
            /// All that this version of the crate knows.
            #[doc(hidden)]
            pub const ALL: &[Self] = &[$(Self::$variant),*];

            /// What it is called in the table of the script, and in the [interface](crate::interface).
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            /// The one with this name.
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

neoc_functions! {
    /// `spawn(f, ...) -> thread`. Runs a function, or resumes a coroutine, with these arguments at once, until it waits or ends, and returns the
    /// coroutine. It does not wait for more than that. An error if `f` is neither, or is a coroutine that cannot be resumed. An error that `f`
    /// raises and nothing catches is not raised here: `neoc` tells it, and the other tasks go on.
    Spawn = "spawn",
    /// `defer(f, ...) -> thread`. As [`Self::Spawn`], but `f` runs only after everything whose turn it is already, and the caller goes on first.
    /// `f` can be the running coroutine, which gets a turn once it has yielded. An error if `f` is neither a function nor a coroutine. An error
    /// of `f` is told when it runs. If nothing else is left to do then, it is the result of the script.
    Defer = "defer",
    /// `delay(seconds, f, ...) -> thread`. As [`Self::Defer`], but `f` gets its turn once this time has passed, which is read as for
    /// [`Self::Wait`]. An error if `seconds` is neither a number nor a duration, or `f` neither a function nor a coroutine.
    Delay = "delay",
    /// `wait(seconds?) -> number`. Waits, and lets others run for that time. Returns how many seconds it took. `seconds` is a number or a
    /// duration of `@lute/time`, in whole milliseconds. Without it, and for what is below 0, no number or no userdata, it is 0. Any other
    /// userdata is an error. A limit of the host can stop the script while it waits. If something else resumes the coroutine meanwhile, it
    /// goes on with what that gives it, and once more when the time has come.
    Wait = "wait",
    /// `create_vm(path) -> table`. Loads the module at `path` in a new VM on a new thread, with the same permissions. A relative path
    /// starts at the file of the Luau function that calls this, as with `require`: a facade that wraps it uses its own file, and one that
    /// passes the function on as it is uses the script's. Given to `pcall` or to what runs a coroutine, no Luau function calls it, and it
    /// fails. It does not yield: the whole script waits, with all its tasks, until the module has loaded. The table has a function for each
    /// one that the module returns under a text. A call of one waits for the other VM while other tasks go on, with copies of the arguments
    /// and results: `nil`, booleans, numbers, vectors, texts, buffers and tables of these. An error if the script has limits, the program
    /// makes no VMs, the module cannot be loaded or returns no table, and for a call whose function fails.
    CreateVm = "create_vm",
    /// `compile(source, options?) -> bytecode`. Compiles Luau. `options` can have the numbers `optimizationlevel`, `debuglevel` and
    /// `coveragelevel`, each 1 if the table leaves it out. Without a table, there is no coverage. Returns a value whose field `bytecode` is a
    /// text. A source with a mistake is no error here, but in [`Self::Load`]. An error if `source` is no text, an option is no number, the source
    /// is nested too deeply, or there is no memory. It does not wait.
    Compile = "compile",
    /// `load(bytecode, chunkname, env?) -> function`. Makes a function of what [`Self::Compile`] has returned. `chunkname` is what errors name,
    /// and with an `@` in front the path from which `require` and [`Self::CreateVm`] start in it. Its globals are `env`, or without one those
    /// of the running code that calls `load`, which in a module are the module's own. An error if the source had a mistake, or an argument is
    /// of another type. It does not wait.
    Load = "load",
    /// `resolve_module(path, fromchunkname) -> string`. The path of the file or folder that `require(path)` would mean in the script with the name
    /// `fromchunkname`, which starts with `@`. A relative one of these starts at the current folder, not at the file of the caller. It loads no
    /// module, but runs `.config.luau` files to find aliases. An error if nothing is there, and for a wrong argument. It does not wait.
    ResolveModule = "resolve_module",
    /// `type_of_module(path) -> table?`. The types of what the module at `path` returns, as Lute's `typeofModule` gives them, or `nil` if there is
    /// no file. A relative path starts at the current folder, not at the file of the caller, and `-` is stdin, which needs the permission for
    /// `@lute/io`. It does not yield: the whole script waits. Its limits of time and memory hold. An error if the syntax is nested too deeply,
    /// there is no memory, or `path` is no text.
    TypeOfModule = "type_of_module",
}
