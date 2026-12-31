/// Makes [`NeocFunction`], so that each function and its name are written once.
macro_rules! neoc_functions {
    ($($(#[$doc:meta])* $variant:ident = $name:literal,)*) => {
        /// A function of `neoc` that a module can have in its tables, with [`Module::from_neoc`](crate::Module::from_neoc). The library
        /// calls neither `neoc` nor Luau: the package's Luau files get the function.
        ///
        /// Each is the function of Lute 1.0.0 that it names here, with the same arguments, results, errors and oddities, and it stays that.
        /// `neoc`'s tests compare them with Lute, and list the differences. What is said here is only what a package should know besides.
        /// Some can be `neoc`'s own, which name no function of Lute: what is said here is then what they do, and it stays that too. Another
        /// behaviour gets another name.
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
    /// `task.spawn` of `@lute/task`: runs a function or coroutine at once, until it waits or ends. An error that nothing in it catches is
    /// told, and the caller goes on.
    Spawn = "spawn",
    /// `task.defer` of `@lute/task`: gives a function or coroutine a turn after those that have one already.
    Defer = "defer",
    /// `task.delay` of `@lute/task`: gives a function or coroutine a turn once so many seconds have passed.
    Delay = "delay",
    /// `task.wait` of `@lute/task`: lets others have their turns for so many seconds, and returns how many it were.
    ///
    /// As with all that waits, something else can resume the coroutine meanwhile.
    Wait = "wait",
    /// `task.resume` of `@lute/task`: as [`Self::Spawn`], but takes only a coroutine.
    Resume = "resume",
    /// `task.deferSelf` of `@lute/task`: gives the running coroutine a turn after those that have one already, and lets them have theirs.
    ///
    /// As with all that waits, something else can resume the coroutine meanwhile. It still gets that turn then.
    DeferSelf = "defer_self",
    /// `vm.create` of `@lute/vm`: loads a module in a new VM on another thread, and returns its functions. The other VM has the permissions of
    /// this one.
    ///
    /// A relative path starts at the file of the Luau function that calls this. So a package that passes it on as it is gives its users their
    /// own paths, and a function around it starts at the file of the package. If `pcall` calls it, there is no such file, and it fails.
    CreateVm = "create_vm",
    /// `luau.parse` of `@lute/luau`: makes a frozen tree of a source, with its spaces and comments. A mistake in the source is an error.
    Parse = "parse",
    /// `luau.parseExpr` of `@lute/luau`: as [`Self::Parse`], for a source that is one expression.
    ParseExpr = "parse_expr",
    /// `luau.span.create` of `@lute/luau`: makes a place in a source, as the trees of [`Self::Parse`] have them, from a table with its four
    /// numbers.
    CreateSpan = "create_span",
    /// `luau.compile` of `@lute/luau`: makes bytecode for the Luau of this `neoc`. For a mistake in the source, [`Self::Load`] raises the error.
    Compile = "compile",
    /// `luau.load` of `@lute/luau`: makes a function of what [`Self::Compile`] has returned.
    ///
    /// Without its third argument, the function has the globals of the coroutine that runs, which are those of the script and not of the
    /// package. Pass a table to keep them apart.
    Load = "load",
    /// `luau.resolveModule` of `@lute/luau`: finds the file of a module without loading it.
    ///
    /// It does not find all that `require` does: modules that a host has linked, and that are no files, are missing.
    ResolveModule = "resolve_module",
    /// `luau.typeofModule` of `@lute/luau`: finds out the types of what a module returns, without running it.
    ///
    /// For the path `-`, the module is what comes in on stdin until its end, and nothing else runs meanwhile. A script needs a permission of its own
    /// for that, which is `@neoc/stdio` in `neoc`.
    TypeOfModule = "type_of_module",
    /// `neoc`'s own. Takes nothing, and returns the arguments that the host gave the script, in a new list of texts on each call. The first is
    /// the script's name as the host gave it. They are bytes, which need not be UTF-8. The list is empty if the host gave none, as with
    /// `Vm::run` of `luau-vm`. A VM of [`Self::CreateVm`] gets those of the VM that created it, at any depth.
    ScriptArguments = "script_arguments",
    /// `neoc`'s own. Writes out what `print` has left in the buffer of C, and what Rust's stdout still has. A package calls it before its library writes to
    /// stdout, or what was printed earlier can come out later. It waits while the output is full.
    FlushOutput = "flush_output",
    /// `neoc`'s own. Ends the program with the status that it takes, a whole number. It never returns. What `print` has written gets out, and so does what
    /// libraries with a [flush hook](crate::interface::FlushEntry) had queued, unless one of these takes too long. A host can have more of
    /// its own to do first.
    Exit = "exit",
    /// `neoc`'s own. Waits for input, while the other coroutines go on. Returns up to 64 KiB of stdin as bytes: a line from a terminal, and from a pipe or
    /// a file what is there. `nil` at the end of the input. An error of the system is raised with its message. If the coroutine is closed
    /// meanwhile, what comes next is lost.
    ReadInput = "read_input",
    /// `neoc`'s own. Says that another program is about to get the stdin of this one. A package calls it before it starts such a program.
    /// It waits for a question that the host is asking, and reads nothing. From its return on, the host asks nothing for the rest of the
    /// process, in any VM. Nothing takes that back, also if the program does not start or has ended. Reads go on as before.
    ShareInput = "share_input",
}
