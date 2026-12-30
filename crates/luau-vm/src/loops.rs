//! `for .. in value` over a Rust value that a script holds, with Rust's own iterator.
//!
//! The iterator borrows from the value as long as the loop goes on, and that is a borrow of its `RefCell` like any other. So a
//! function that only reads the value works during a loop. One that changes or takes it finds it borrowed, and then
//! [`Loops::end_all`] drops the iterators first. A value that nobody loops over pays nothing for this in a call.

use std::{
    cell::{Cell, Ref, RefCell},
    mem, ptr,
    rc::{Rc, Weak},
};

#[cfg(test)]
mod tests;

use luau_sys::*;

use crate::{
    object::{Content, borrow_shared, short_name},
    state::{Returned, State, c_function},
    typed::{Value, catch_or_raise, drop_quietly},
};
use neoc_module::{raise_no_memory, room_for_parts};

/// The loops that borrow from one value.
#[derive(Default)]
pub(crate) struct Loops(Cell<Vec<Weak<dyn Borrows>>>);

/// A loop over a value of any type.
trait Borrows {
    /// Panics if the iterator is running right now, since it would still borrow from the value. Its code has no way to get here: only
    /// a function that a script calls and Luau's collector do, and the script waits for the iterator.
    fn end(&self, ended_by: Option<&Rc<str>>);
}

impl Loops {
    /// Panics as [`room_for_one`] does if the list cannot grow.
    fn add(&self, another: Weak<dyn Borrows>) {
        let mut all = self.0.take();
        // Those that are over stay in the list until it is full. To look for them each time would make a loop in a loop slow.
        if all.len() == all.capacity() {
            all.retain(|one| one.strong_count() > 0);
        }
        let has_room = all.try_reserve(1).is_ok();
        if has_room {
            all.push(another);
        }
        self.0.set(all);
        if !has_room {
            raise_no_memory();
        }
    }

    /// Nothing borrows from the value for a loop after this. `ended_by` is the function that the next step of each loop names, or
    /// `None` if no script can take that step. All of them share the name, so a caller that has room for it once has enough.
    /// If this panics, the value must stay as it is, so then the process has to end.
    #[cold]
    pub(crate) fn end_all(&self, ended_by: Option<&str>) {
        let ended_by = ended_by.map(Rc::from);
        for one in self.0.take() {
            if let Some(one) = one.upgrade() {
                one.end(ended_by.as_ref());
            }
        }
    }
}

type Iter<T> = <&'static T as IntoIterator>::IntoIter;

/// A loop, which its function has for each step.
struct Loop<T: 'static>(Rc<RefCell<Progress<Running<T>>>>)
where
    &'static T: IntoIterator;

/// How far a loop is. `R` is its iterator with what it borrows, also for the objects of native modules.
pub(crate) enum Progress<R> {
    Runs(R),
    /// At the last entry.
    Finished,
    /// The function that changed or took the value.
    EndedBy(Rc<str>),
}

/// Rust drops these in this order: nothing borrows from the value when the `Ref` lets it go.
struct Running<T: 'static>
where
    &'static T: IntoIterator,
{
    iterator: Iter<T>,
    _borrow: Ref<'static, T>,
}

impl<R> Borrows for RefCell<Progress<R>> {
    fn end(&self, ended_by: Option<&Rc<str>>) {
        let mut progress = self.borrow_mut();
        if let Progress::Runs(_) = *progress {
            drop_quietly(mem::replace(
                &mut *progress,
                ended_by.map_or(Progress::Finished, |name| {
                    Progress::EndedBy(Rc::clone(name))
                }),
            ));
        }
    }
}

/// A new loop over the value that has these `loops`. `running` must drop its iterator before it lets the value go. Panics if there is
/// no memory, and drops `running` then.
pub(crate) fn begin<R: 'static>(loops: &Loops, running: R) -> Rc<RefCell<Progress<R>>> {
    room_for_parts();
    let progress = Rc::new(RefCell::new(Progress::Runs(running)));
    loops.add(Rc::downgrade(&progress) as _);
    progress
}

/// What the next step of a loop says that `function` has ended.
#[cold]
pub(crate) fn about_ended(function: &str, type_name: &str) -> String {
    format!(
        "'{function}' ended this loop, because it can change the {type_name}. Change it after the loop instead"
    )
}

/// The function behind `__iter` for a type. `give` makes what the script gets from an entry.
///
/// `F` cannot keep an entry, because it takes one of any lifetime.
pub(crate) const fn start_function<T, F, R>(give: F) -> lua_CFunction
where
    T: 'static,
    for<'a> &'a T: IntoIterator,
    F: for<'a> Fn(<&'a T as IntoIterator>::Item) -> R + Copy + 'static,
    R: for<'call> Value<During<'call> = R>,
{
    c_function(move |state: State<'_>| {
        let step = c_function(move |state: State<'_>| step::<T, F, R>(give, state));
        start::<T>(state, step.call)
    })
    .call
}

fn start<T: 'static>(state: State<'_>, step: lua_CFunction) -> Returned<'_>
where
    &'static T: IntoIterator,
{
    let borrow = borrow_shared::<T>(&state, 1);
    let owned = state.object::<T>(1).expect("it is borrowed");
    // SAFETY: only the lifetime changes, and nothing uses the value or the `Ref` after it has ended: `Stored` ends all loops in the
    // list before it drops the value, which stays in its place until then. The loop is in the list as soon as there is an iterator. If
    // something panics before that, the `Ref` goes while the script's argument still keeps the value. No entry stays behind either:
    // `give` takes one of any lifetime, and its result is of one type for all of them.
    let (borrow, value) = unsafe {
        let borrow = mem::transmute::<Ref<'_, T>, Ref<'static, T>>(borrow);
        let value: &'static T = &*ptr::from_ref(&*borrow);
        (borrow, value)
    };
    let progress = catch_or_raise(&state, || {
        let iterator = value.into_iter();
        let running = Running {
            iterator,
            _borrow: borrow,
        };
        begin(owned.loops(), running)
    });
    state.return_step(step, Loop(progress))
}

fn step<'call, T, F, R>(give: F, state: State<'call>) -> Returned<'call>
where
    T: 'static,
    for<'a> &'a T: IntoIterator,
    F: for<'a> Fn(<&'a T as IntoIterator>::Item) -> R,
    R: for<'any> Value<During<'any> = R>,
{
    let content = state.kept_for_step::<Loop<T>>().content().borrow();
    let Content::Here(Loop(progress)) = &*content else {
        unreachable!("no function takes it")
    };
    let entry = catch_or_raise(&state, || {
        let mut progress = progress.borrow_mut();
        match &mut *progress {
            Progress::Runs(running) => {
                let entry = running.iterator.next();
                if entry.is_none() {
                    *progress = Progress::Finished;
                }
                Ok(entry.map(give))
            }
            Progress::Finished => Ok(None),
            Progress::EndedBy(function) => Err(about_ended(function, &short_name::<T>())),
        }
    });
    match entry {
        Ok(entry) => Option::<R>::give(entry, state),
        Err(problem) => state.raise(&problem),
    }
}
