//! The functions of neoc that a host gives to native modules.

use std::collections::BTreeSet;

use neoc_module::{NeocFunction, needs};

use crate::{
    child, luau,
    program::{self, end_program},
    state::{NativeFunction, State, c_function},
    tasks,
    typed::call,
};

/// A function of `neoc` that native modules of a VM can have, for [`Vm::offer_to_native_modules`](crate::Vm::offer_to_native_modules).
///
/// Each one is a constant of its own, and only [`Self::ALL`] has all of them. So a program links only what it names, and what it does not name
/// can stay out of it, such as the type checker of Luau and other VMs.
#[derive(Clone, Copy)]
pub struct NativeOffer {
    pub(super) function: NeocFunction,
    pub(super) native: NativeFunction,
}

impl NativeOffer {
    const fn new(function: NeocFunction, native: NativeFunction) -> Self {
        Self { function, native }
    }

    pub const SPAWN: Self = Self::new(NeocFunction::Spawn, tasks::SPAWN);
    pub const DEFER: Self = Self::new(NeocFunction::Defer, tasks::DEFER);
    pub const DELAY: Self = Self::new(NeocFunction::Delay, tasks::DELAY);
    pub const WAIT: Self = Self::new(NeocFunction::Wait, tasks::WAIT);
    pub const RESUME: Self = Self::new(NeocFunction::Resume, tasks::RESUME);
    pub const DEFER_SELF: Self = Self::new(NeocFunction::DeferSelf, tasks::DEFER_SELF);
    pub const CREATE_VM: Self = Self::new(NeocFunction::CreateVm, child::CREATE);
    pub const PARSE: Self = Self::new(NeocFunction::Parse, luau::PARSE);
    pub const PARSE_EXPR: Self = Self::new(NeocFunction::ParseExpr, luau::PARSE_EXPR);
    pub const CREATE_SPAN: Self = Self::new(NeocFunction::CreateSpan, luau::CREATE_SPAN);
    pub const COMPILE: Self = Self::new(NeocFunction::Compile, luau::COMPILE);
    pub const LOAD: Self = Self::new(NeocFunction::Load, luau::LOAD);
    pub const RESOLVE_MODULE: Self = Self::new(NeocFunction::ResolveModule, luau::RESOLVE_MODULE);
    pub const TYPE_OF_MODULE: Self = Self::new(NeocFunction::TypeOfModule, luau::TYPEOF_MODULE);
    pub const SCRIPT_ARGUMENTS: Self =
        Self::new(NeocFunction::ScriptArguments, tasks::SCRIPT_ARGUMENTS);
    pub const FLUSH_OUTPUT: Self = Self::new(NeocFunction::FlushOutput, program::FLUSH_OUTPUT);
    /// Ends the process with [`end_program`]. A host that has something of its own to do first uses [`Self::exit`].
    pub const EXIT: Self = Self::exit(|_| {});
    pub const READ_INPUT: Self = Self::new(NeocFunction::ReadInput, program::READ_INPUT);
    pub const SHARE_INPUT: Self = Self::new(NeocFunction::ShareInput, program::SHARE_INPUT);

    /// As [`Self::EXIT`], for a host that has something of its own to do first: `before` gets the status that the script gives. It
    /// cannot capture anything, and any VM can call it on its thread. If it returns, [`end_program`] ends the process. A `before`
    /// that waits for somebody calls [`release_native_libraries`](crate::release_native_libraries) first: who it waits for can be
    /// waiting for the end of something that a library has open.
    ///
    /// ```
    /// use luau_vm::NativeOffer;
    ///
    /// const EXIT: NativeOffer = NativeOffer::exit(|status| eprintln!("ends with {status}"));
    /// ```
    pub const fn exit<F>(before: F) -> Self
    where
        F: Fn(i32) + Copy + Send + Sync + 'static,
    {
        let native = c_function(move |state: State<'_>| {
            let exit = move |status: i32| -> () {
                before(status);
                end_program(status)
            };
            call(&exit, state)
        });
        Self::new(NeocFunction::Exit, native)
    }

    /// The first four that schedule. It never gets more, so that a host that names it offers nothing new after an update:
    /// [`Self::RESUME`] and [`Self::DEFER_SELF`] are apart.
    pub const TASKS: &'static [Self] = &[Self::SPAWN, Self::DEFER, Self::DELAY, Self::WAIT];

    /// All of them, as `neoc` offers them.
    pub const ALL: &'static [Self] = &[
        Self::SPAWN,
        Self::DEFER,
        Self::DELAY,
        Self::WAIT,
        Self::RESUME,
        Self::DEFER_SELF,
        Self::CREATE_VM,
        Self::PARSE,
        Self::PARSE_EXPR,
        Self::CREATE_SPAN,
        Self::COMPILE,
        Self::LOAD,
        Self::RESOLVE_MODULE,
        Self::TYPE_OF_MODULE,
        Self::SCRIPT_ARGUMENTS,
        Self::FLUSH_OUTPUT,
        Self::EXIT,
        Self::READ_INPUT,
        Self::SHARE_INPUT,
    ];

    /// The [names](neoc_module::needs) of what a VM with these offers has for native modules.
    #[doc(hidden)]
    pub fn names(offers: &[Self]) -> Vec<&'static str> {
        let functions = offers.iter().map(|offer| offer.function.name());
        needs::INTERFACE.into_iter().chain(functions).collect()
    }

    /// Fails if a library with these needs is not for a VM with these offers.
    pub(crate) fn expect_met(offers: &[Self], needs: &BTreeSet<String>) -> Result<(), String> {
        let needs = needs.iter().map(String::as_str);
        needs::refusal(needs, &Self::names(offers)).map_or(Ok(()), Err)
    }
}
