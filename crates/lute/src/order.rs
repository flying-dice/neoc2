//! In which order a script gets what has finished while it was busy. libuv, which Lute uses, looks at one kind after the other, and only then at times. `neoc` lets calls go on in the
//! order in which they were woken, so whoever comes later here lets others go first.

/// What a call has waited for, in the order of libuv, with how often it lets others go first. What another VM answers is before all of these.
///
/// Two apart, because a call may be one ahead: what it waits for can be there already when it starts, before the script goes on.
#[derive(Clone, Copy)]
pub enum Kind {
    File = 2,
    Input = 4,
    Program = 6,
}

/// For a call that has finished.
pub async fn let_others_first(kind: Kind) {
    for _ in 0..kind as u8 {
        tokio::task::yield_now().await;
    }
}
