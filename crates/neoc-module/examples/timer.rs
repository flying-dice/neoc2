//! The native module that the tests load beside `clock`: it has a `Duration` of its own, which is not the one of `clock`.

use std::{
    fmt,
    sync::atomic::{AtomicU32, Ordering},
};

use neoc_module::{ErrorCode, Methods, Module, Object, ScriptObject};

/// How many durations were freed, of all VMs.
static FREED: AtomicU32 = AtomicU32::new(0);

struct Duration {
    seconds: f64,
}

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
        methods.add("as_secs_f64", |duration: &Duration| duration.seconds)
    }
}

fn from_secs_f64(seconds: f64) -> Result<Object<Duration>, NotADuration> {
    if !(seconds >= 0.0 && seconds.is_finite()) {
        return Err(NotADuration);
    }
    Ok(Object::new(Duration { seconds }))
}

/// How long a timer for this would wait.
fn wait_ms(duration: &Duration) -> f64 {
    duration.seconds * 1000.0
}

fn double(duration: &mut Duration) {
    duration.seconds *= 2.0;
}

fn stop(_duration: Object<Duration>) {}

neoc_module::export!(|| {
    Module::new()
        .module(
            "Duration",
            Module::new().function("from_secs_f64", from_secs_f64),
        )
        .function("wait_ms", wait_ms)
        .function("double", double)
        .function("stop", stop)
        .function("freed", || FREED.load(Ordering::Relaxed))
});
