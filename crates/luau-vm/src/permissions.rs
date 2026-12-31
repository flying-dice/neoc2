//! What scripts may reach outside of the VM. The host decides it for each module.

/// Says which modules the scripts of one VM get. A grant covers all that the module can do. This is consent, and no
/// sandbox: a script that gets a module for files or programs can use it to reach the rest.
///
/// A module is named as scripts load it, such as `@shop/stock`. Each module that is directly inside a [`Module`] is asked
/// about by itself, as `@shop/stock/fruit`, and brings all that is inside it. The [`Module`] around it is only asked about
/// if it has functions of its own.
///
/// A native module comes by the name in [`NativeLibrary::module_to_allow`](crate::NativeLibrary::module_to_allow), such as `pears`. That is
/// not the path that scripts load it by.
///
/// A panic in one of these functions ends the process.
///
/// [`Module`]: crate::Module
pub trait Permissions {
    /// Whether scripts have this module without [`Self::ask`]. A loop over a [`Module`](crate::Module) finds only what
    /// is inside it and allowed when it is loaded. `origin` is as for [`Self::ask`]: a host can allow a native module from
    /// one place and not another one with the same name.
    fn is_allowed(&self, module: &str, origin: Option<&str>) -> bool;

    /// Called when a script uses a module that was not allowed, and again if it was refused and the script tries once
    /// more. `origin` is what [`NativeLibrary::origin`](crate::NativeLibrary::origin) says, for a native module only. `place` is where the script asks, such
    /// as `main.luau:3`, or empty if that is not known. If a script has loaded a source under this name with
    /// [`luau_functions`](crate::luau_functions), `place` can be wrong, and has more behind the line:
    /// `main.luau:3, or source that a script has loaded under this name`. After very many such names it has this behind every line. The error is what the script gets
    /// to see, behind the place. The VM keeps what was allowed
    /// once until the next [`Vm::run`](crate::Vm::run), and then asks again.
    ///
    /// The host remembers its own answers, and forgets them itself if they are not for the next run. If several files need the permission for one module, or a module can be
    /// loaded in two ways, this is called for each, unless [`Self::is_allowed`] says yes by then.
    fn ask(&self, module: &str, origin: Option<&str>, place: &str) -> Result<(), String>;
}

/// For scripts that you trust as your own program: they get every module.
pub struct Everything;

impl Permissions for Everything {
    fn is_allowed(&self, _: &str, _: Option<&str>) -> bool {
        true
    }

    fn ask(&self, _: &str, _: Option<&str>, _: &str) -> Result<(), String> {
        Ok(())
    }
}
