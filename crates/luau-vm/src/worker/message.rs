//! All that crosses between the VM of a script and that of a worker. What can be of any size is a [`Copied`] in here, which has its room in the
//! budget. So keep these free of `String`, `Vec` and the like.

use std::{ffi::CStr, sync::Arc};

use tokio::sync::oneshot;

use crate::{
    budget::{Budget, Full},
    copied::{Copied, Failure},
};

use super::Outcome;

/// What a new worker gets.
pub(super) struct Start {
    pub script: ScriptName,
    /// Of its module, as the script gave it.
    pub path: Copied,
    /// Of the script that all workers work for.
    pub outcome: Arc<Outcome>,
}

/// The name of the script that starts a worker. The worker goes by it, so that `require` finds the module from there.
pub(super) struct ScriptName(Copied);

impl ScriptName {
    pub fn new(name: &CStr, budget: &Arc<Budget>) -> Result<Self, Full> {
        Copied::of_text(name.to_bytes_with_nul(), budget).map(Self)
    }

    pub fn get(&self) -> &CStr {
        let name = self
            .0
            .text()
            .and_then(|text| CStr::from_bytes_with_nul(text).ok());
        name.expect("made from one")
    }
}

/// A call of a worker.
pub(super) struct Request {
    /// Its place among the functions of the worker, from 1.
    pub function: usize,
    pub arguments: Copied,
    pub reply: oneshot::Sender<Reply>,
}

/// The answer to a call, or to a start: then it is a list with the names of the functions.
pub(super) type Reply = Result<Copied, Failure>;
