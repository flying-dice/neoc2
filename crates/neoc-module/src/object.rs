//! Rust values that stay in the library while scripts hold them.

use std::{
    any::{TypeId, type_name},
    ffi::c_void,
    marker::PhantomData,
    mem,
    panic::{AssertUnwindSafe, catch_unwind},
    thread,
};

use crate::{
    interface::{self, Payload, Returned, kind},
    module::Described,
    typed::{Argument, Function, Sealed, Value, drop_panic, plain},
};

/// A Rust value that a script holds. A function returns one to give it away, and takes one to have it for itself, after which the script's
/// is gone. That is how a script closes something. To only use what a script holds, a function takes a `&T` or `&mut T`. The `T` implements
/// [`ScriptObject`].
///
/// ```
/// use neoc_module::{Methods, Module, Object, ScriptObject};
///
/// struct Basket(Vec<String>);
///
/// impl ScriptObject for Basket {
///     const NAME: &'static str = "Basket";
///
///     fn methods(methods: Methods<Self>) -> Methods<Self> {
///         methods.add("put", put).add("close", close)
///     }
/// }
///
/// fn open() -> Object<Basket> {
///     Object::new(Basket(Vec::new()))
/// }
///
/// fn put(basket: &mut Basket, fruit: &str) {
///     basket.0.push(fruit.to_owned());
/// }
///
/// fn close(basket: Object<Basket>) -> usize {
///     basket.into_inner().0.len()
/// }
///
/// neoc_module::export!(|| Module::new().function("open", open));
/// # assert!(!neoc_module_v2().is_null());
/// ```
///
/// A function that takes an `Object<T>` cannot also have an `Option`, a `Vec<&str>`, a `Vec<&[u8]>` or an [`Exact`](crate::Exact), but it can have an
/// `Option` of a 64-bit integer, which `neoc` checks. The library checks the others after `neoc` has given the object away, so a wrong value would destroy it:
///
/// ```compile_fail
/// use neoc_module::{Module, Object, ScriptObject};
///
/// struct Basket;
/// impl ScriptObject for Basket {
///     const NAME: &'static str = "Basket";
/// }
///
/// Module::new().function("close", |_: Object<Basket>, _: Option<u32>| {});
/// ```
///
/// ```compile_fail
/// use neoc_module::{Module, Object, ScriptObject};
///
/// struct Basket;
/// impl ScriptObject for Basket {
///     const NAME: &'static str = "Basket";
/// }
///
/// Module::new().function("close", |_: Vec<&str>, _: Object<Basket>| {});
/// ```
///
/// ```compile_fail
/// use neoc_module::{Module, Object, ScriptObject};
///
/// struct Basket;
/// impl ScriptObject for Basket {
///     const NAME: &'static str = "Basket";
/// }
///
/// Module::new().function("close", |_: Object<Basket>, _: Vec<&[u8]>| {});
/// ```
///
/// The value is dropped when a script can no longer reach it, or when its VM ends. Only the end of the process can leave one that is not
/// dropped. It stays on the thread of its VM, so it need not be `Send` or `Sync`.
///
/// The `T` must be `'static`, because a script can keep it for as long as the VM is there.
pub struct Object<T>(Option<T>);

impl<T> Object<T> {
    pub const fn new(value: T) -> Self {
        Self(Some(value))
    }

    /// Gives the value out. If it panics when dropped, `Object` no longer catches that while another panic unwinds.
    pub fn into_inner(mut self) -> T {
        self.0.take().expect("only this takes it")
    }
}

/// While one panic unwinds, Rust ends the process if another one leaves a destructor. A script could cause that with two
/// values that a function drops.
impl<T> Drop for Object<T> {
    fn drop(&mut self) {
        if mem::needs_drop::<T>() && thread::panicking() {
            drop_quietly(self.0.take());
        }
    }
}

fn drop_quietly<T>(value: T) {
    if let Err(panic) = catch_unwind(AssertUnwindSafe(|| drop(value))) {
        drop_panic(panic);
    }
}

/// A type of Rust values that scripts can hold as objects. A function that takes or returns one of it is all that a module needs to have it.
///
/// Only such a type can be an object, so a reference to another one does not compile as an argument:
///
/// ```compile_fail
/// fn double(number: &u32) -> u32 {
///     number * 2
/// }
///
/// neoc_module::Module::new().function("double", double);
/// ```
///
/// ```compile_fail
/// fn length(text: &String) -> usize {
///     text.len()
/// }
///
/// neoc_module::Module::new().function("length", length);
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is no type of objects",
    note = "a function can take a `&T` or `&mut T`, and take or return a `neoc_module::Object<T>`, only for a `T` that implements \
            `neoc_module::ScriptObject`. For a text, take a `&str`, and a number as it is"
)]
pub trait ScriptObject: Sized + 'static {
    /// What `typeof` gives in scripts, and their errors have.
    const NAME: &'static str;

    /// The functions that scripts call as `object:name()`: add each with [`Methods::add`]. Without this, there are none.
    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods
    }
}

/// The methods of a [`ScriptObject`].
pub struct Methods<T> {
    methods: Vec<Described>,
    of: PhantomData<fn(T)>,
}

impl<T: ScriptObject> Methods<T> {
    /// Adds a function that takes the object first, as `&T`, `&mut T` or [`Object<T>`]. It runs on the thread of the script, which waits for it,
    /// as for [`Module::function`](crate::Module::function).
    ///
    /// # Panics
    /// The module that has this type panics when it is made if the first argument of a method is not the object.
    pub fn add<F, Arguments, R>(mut self, name: &'static str, function: F) -> Self
    where
        F: for<'call> Function<'call, Arguments, R> + Sync + 'static,
    {
        self.methods.push(Described::new(name, function, 0));
        self
    }
}

/// Tells the types of objects from each other, describes one, and names it for a mistake of the author.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct TypeOf {
    id: fn() -> TypeId,
    pub(crate) name: fn() -> &'static str,
    pub(crate) describe: fn() -> DescribedType,
}

impl TypeOf {
    pub(crate) const fn of<T: ScriptObject>() -> Self {
        Self {
            id: TypeId::of::<T>,
            name: type_name::<T>,
            describe: describe::<T>,
        }
    }

    pub(crate) fn is(self, other: Self) -> bool {
        (self.id)() == (other.id)()
    }
}

/// What a [`ScriptObject`] says about itself, of any type.
pub(crate) struct DescribedType {
    pub(crate) of: TypeOf,
    pub(crate) name: &'static str,
    pub(crate) methods: Vec<Described>,
    pub(crate) free: unsafe extern "C" fn(*mut c_void),
}

fn describe<T: ScriptObject>() -> DescribedType {
    let methods = T::methods(Methods {
        methods: Vec::new(),
        of: PhantomData,
    });
    DescribedType {
        of: TypeOf::of::<T>(),
        name: T::NAME,
        methods: methods.methods,
        free: free::<T>,
    }
}

/// What `neoc` calls for an object that it still has.
///
/// # Safety
/// The pointer must be an object of this type, which [`Value::give`] has made, and nothing may use it after this.
unsafe extern "C" fn free<T>(object: *mut c_void) {
    // SAFETY: as above.
    let object = unsafe { Box::from_raw(object.cast::<T>()) };
    drop_quietly(object);
}

/// Plain data has no objects, and an [`Either`](crate::Either) with one does not compile.
macro_rules! never_in_data {
    () => {
        fn fits_data(_: &interface::Data) -> bool {
            false
        }

        unsafe fn read_data<'call>(_: &interface::Data) -> Result<Self::During<'call>, String> {
            unreachable!("no object is read from plain data")
        }
    };
}

impl<T: ScriptObject> Sealed for &T {}

impl<T: ScriptObject> Argument for &T {
    type During<'call> = &'call T;
    const KIND: u32 = kind::OBJECT;
    const TYPE: Option<TypeOf> = Some(TypeOf::of::<T>());

    never_in_data!();

    unsafe fn read<'call>(payload: &Payload) -> Result<&'call T, String> {
        // SAFETY: as above. `neoc` passes an object of the type that the function names, which nothing changes during the call.
        Ok(unsafe { &*payload.object.cast::<T>() })
    }
}

impl<T: ScriptObject> Sealed for &mut T {}

impl<T: ScriptObject> Argument for &mut T {
    type During<'call> = &'call mut T;
    const KIND: u32 = kind::OBJECT_TO_CHANGE;
    const TYPE: Option<TypeOf> = Some(TypeOf::of::<T>());

    never_in_data!();

    unsafe fn read<'call>(payload: &Payload) -> Result<&'call mut T, String> {
        // SAFETY: as above. `neoc` passes an object of the type that the function names, which no other argument has.
        Ok(unsafe { &mut *payload.object.cast::<T>() })
    }
}

impl<T: ScriptObject> Sealed for Object<T> {}

impl<T: ScriptObject> Argument for Object<T> {
    type During<'call> = Self;
    const KIND: u32 = kind::OBJECT_TO_TAKE;
    const TYPE: Option<TypeOf> = Some(TypeOf::of::<T>());

    never_in_data!();

    unsafe fn read<'call>(payload: &Payload) -> Result<Self::During<'call>, String> {
        // SAFETY: as above. `neoc` passes an object of the type that the function names, which `give` has made with a `Box`, and gives it
        // away with this call.
        Ok(Self::new(*unsafe {
            Box::from_raw(payload.object.cast::<T>())
        }))
    }
}

impl<T: ScriptObject> Value for Object<T> {
    type During<'call> = Self;
    const KIND: u32 = kind::OBJECT;
    const TYPE: Option<TypeOf> = Some(TypeOf::of::<T>());

    fn give(value: Self) -> Returned {
        let object = Box::into_raw(Box::new(value.into_inner())).cast();
        plain(<Self as Value>::KIND, Payload { object })
    }
}
