//! What scripts may reach outside of the VM. The host decides it for each module.

use crate::run_end::RunEnd;

/// Says which modules the scripts of one VM get. A grant covers all that the module can do. This is consent, and no
/// sandbox: a script that gets a module for files or programs can use it to reach the rest.
///
/// A module is named as scripts load it, such as `@lute/fs`. Each module that is directly inside a [`Module`] is asked
/// about by itself, as `@rust/std/fs`, and brings all that is inside it. The [`Module`] around it is only asked about
/// if it has functions of its own.
///
/// A panic in one of these functions ends the process.
///
/// [`Module`]: crate::Module
pub trait Permissions {
    /// Whether scripts have this module without [`Self::ask`]. A loop over a [`Module`](crate::Module) finds only what
    /// is inside it and allowed when it is loaded.
    fn is_allowed(&self, module: &str) -> bool;

    /// Called when a script uses a module that was not allowed, and again if it was refused and the script tries once
    /// more. `place` is where, such as `main.luau:3`, or empty if that is not known. The error is what the script gets
    /// to see, behind the place. If this waits for somebody, wait with [`RunEnd::wait`] or look at `end`. Once that is over, return soon,
    /// and do not remember an answer that came after it. The script cannot end before, and nobody gets what this returns then, but only why the script had to end. The VM keeps what was allowed
    /// once until the next [`Vm::run`](crate::Vm::run), and then asks again.
    ///
    /// The host remembers its own answers, and forgets them itself if they are not for the next run. If several files need the permission for one module, or a module can be
    /// loaded in two ways, this is called for each, unless [`Self::is_allowed`] says yes by then.
    fn ask(&self, module: &str, place: &str, end: &RunEnd) -> Result<(), String>;
}

/// For scripts that you trust as your own program: they get every module.
pub struct Everything;

impl Permissions for Everything {
    fn is_allowed(&self, _: &str) -> bool {
        true
    }

    fn ask(&self, _: &str, _: &str, _: &RunEnd) -> Result<(), String> {
        Ok(())
    }
}
