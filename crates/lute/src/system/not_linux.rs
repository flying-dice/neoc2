use std::{
    io,
    sync::{LazyLock, Mutex, PoisonError},
};

use sysinfo::{MemoryRefreshKind, RefreshKind, System};

use crate::error::Error;

/// How many threads can run at once, or 1 if the system does not say.
pub fn thread_count() -> u32 {
    // Without the processors that this program may not use. The standard library counts them too.
    #[cfg(windows)]
    let count = core_affinity::get_core_ids().map_or(0, |processors| processors.len());
    #[cfg(not(windows))]
    let count = std::thread::available_parallelism().map_or(0, usize::from);
    count.try_into().unwrap_or(u32::MAX).max(1)
}

/// The name of this computer in its network.
pub fn host_name() -> Result<Vec<u8>, Error> {
    #[cfg(unix)]
    return Ok(rustix::system::uname().nodename().to_bytes().to_owned());
    #[cfg(not(unix))]
    return System::host_name()
        .map(String::into_bytes)
        .map_err(|error| Error::HostName(io::Error::other(error)));
}

/// How many seconds ago the system has started, in whole seconds on macOS.
pub fn uptime() -> Result<f64, Error> {
    #[cfg(windows)]
    let seconds = uptime_lib::get().map(|time| time.as_secs_f64());
    #[cfg(not(windows))]
    let seconds = System::uptime().map(|seconds| seconds as f64);
    seconds.map_err(|error| Error::SystemInformation(io::Error::other(error)))
}

/// The bytes of memory that this computer has, or 0 if it does not say.
pub fn total_memory() -> f64 {
    memory(System::total_memory)
}

/// The bytes that nobody uses, or 0. On macOS without those that it has read ahead from files, which Lute counts too.
pub fn free_memory() -> f64 {
    memory(if cfg!(windows) {
        System::available_memory
    } else {
        System::free_memory
    })
}

fn memory(of: fn(&System) -> u64) -> f64 {
    let known = MemoryRefreshKind::nothing().with_ram();
    // One for all calls, because on macOS each new one keeps something of the system for as long as the program runs.
    static SYSTEM: LazyLock<Mutex<Option<System>>> = LazyLock::new(|| {
        let nothing = RefreshKind::nothing();
        Mutex::new(System::new_with_specifics(nothing).ok())
    });
    let mut system = SYSTEM.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(system) = &mut *system else {
        return 0.0;
    };
    system.refresh_memory_specifics(known);
    of(system) as f64
}

/// Only Linux says in files how long each processor has worked. Elsewhere that takes calls of the system for which there is no safe crate.
pub fn processors() -> Result<Vec<Vec<u8>>, Error> {
    Err(Error::SystemInformation(io::ErrorKind::Unsupported.into()))
}
