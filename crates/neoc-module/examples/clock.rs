//! The native module that the tests load beside `timer`: it hands out durations of Rust's standard library.

use std::{
    fmt,
    sync::atomic::{AtomicU32, Ordering},
    time,
};

use neoc_module::{ErrorCode, Methods, Module, Object, ScriptObject};

/// How many durations were freed, of all VMs.
static FREED: AtomicU32 = AtomicU32::new(0);

struct Duration(time::Duration);

impl Drop for Duration {
    fn drop(&mut self) {
        FREED.fetch_add(1, Ordering::Relaxed);
    }
}

struct NotADuration;

impl fmt::Display for NotADuration {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a duration is a number of seconds from 0 on")
    }
}

impl ErrorCode for NotADuration {
    fn code(&self) -> &str {
        "not_a_duration"
    }
}

impl ScriptObject for Duration {
    const NAME: &'static str = "Duration";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods
            .add("as_secs_f64", Self::as_secs_f64)
            .add("checked_sub", Self::checked_sub)
    }
}

impl Duration {
    fn as_secs_f64(&self) -> f64 {
        self.0.as_secs_f64()
    }

    fn checked_sub(&self, other: &Self) -> Option<Object<Self>> {
        let difference = self.0.checked_sub(other.0)?;
        Some(Object::new(Self(difference)))
    }
}

fn from_secs_f64(seconds: f64) -> Result<Object<Duration>, NotADuration> {
    let duration = time::Duration::try_from_secs_f64(seconds).map_err(|_| NotADuration)?;
    Ok(Object::new(Duration(duration)))
}

neoc_module::export!(|| {
    Module::new()
        .module(
            "Duration",
            Module::new().function("from_secs_f64", from_secs_f64),
        )
        .function("freed", || FREED.load(Ordering::Relaxed))
});
