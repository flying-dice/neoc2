//! The functions of neoc that a host gives to native modules.

use neoc_module::NeocFunction;

use crate::{child, luau, state::NativeFunction, tasks};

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
    pub const CREATE_VM: Self = Self::new(NeocFunction::CreateVm, child::CREATE);
    pub const COMPILE: Self = Self::new(NeocFunction::Compile, luau::COMPILE);
    pub const LOAD: Self = Self::new(NeocFunction::Load, luau::LOAD);
    pub const RESOLVE_MODULE: Self = Self::new(NeocFunction::ResolveModule, luau::RESOLVE_MODULE);
    pub const TYPE_OF_MODULE: Self = Self::new(NeocFunction::TypeOfModule, luau::TYPEOF_MODULE);

    /// Those that only schedule.
    pub const TASKS: &'static [Self] = &[Self::SPAWN, Self::DEFER, Self::DELAY, Self::WAIT];

    /// All of them, as `neoc` offers them.
    pub const ALL: &'static [Self] = &[
        Self::SPAWN,
        Self::DEFER,
        Self::DELAY,
        Self::WAIT,
        Self::CREATE_VM,
        Self::COMPILE,
        Self::LOAD,
        Self::RESOLVE_MODULE,
        Self::TYPE_OF_MODULE,
    ];
}
