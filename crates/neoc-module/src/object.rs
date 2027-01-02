//! Rust values that stay in the library while scripts hold them.

use std::{
    any::{TypeId, type_name},
    ffi::c_void,
    marker::PhantomData,
    mem,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr, thread,
};

use crate::{
    interface::{self, Payload, Returned, flag, kind},
    module::Described,
    typed::{
        Argument, Function, Outcome, Sealed, Single, Value, catch_panic, drop_panic,
        forget_function, forgotten_function, plain,
    },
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
/// A function can also return an `Option<Object<T>>`, for what need not be there: a script gets `nil` for a `None`. It cannot take one.
/// Either can be one of [several results](crate::Module::function), but not of those of an entry of a loop.
///
/// ```
/// use neoc_module::{Module, Object, ScriptObject};
///
/// struct Basket;
/// impl ScriptObject for Basket {
///     const NAME: &'static str = "Basket";
/// }
///
/// Module::new().function("find", |name: &str| (name == "mine").then(|| Object::new(Basket)));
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
/// Module::new().function("close", |_: Option<Object<Basket>>| {});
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

    /// Takes a method out again, if there is one with this name.
    #[doc(hidden)]
    pub fn without(mut self, name: &str) -> Self {
        self.methods.retain(|method| method.name != name);
        self
    }

    /// Lets scripts loop over an object, as in `for name, size in shelf do`, with Rust's iterator of `&T`. The function makes what
    /// they get from each entry of it.
    ///
    /// ```
    /// use neoc_module::{Methods, Module, Object, ScriptObject};
    ///
    /// struct Basket(Vec<String>);
    ///
    /// impl<'a> IntoIterator for &'a Basket {
    ///     type Item = &'a String;
    ///     type IntoIter = std::slice::Iter<'a, String>;
    ///
    ///     fn into_iter(self) -> Self::IntoIter {
    ///         self.0.iter()
    ///     }
    /// }
    ///
    /// impl ScriptObject for Basket {
    ///     const NAME: &'static str = "Basket";
    ///
    ///     fn methods(methods: Methods<Self>) -> Methods<Self> {
    ///         methods.iterable(String::clone)
    ///     }
    /// }
    ///
    /// neoc_module::export!(|| Module::new().function("open", || Object::new(Basket(Vec::new()))));
    /// # assert!(!neoc_module_v2().is_null());
    /// ```
    ///
    /// During a loop, functions can read the object. One that changes or takes it ends the loop: the next step is an error that
    /// names the function. The function cannot capture anything.
    ///
    /// What it returns cannot borrow from the entry, so a text is a `String`, as above. It can also return a `Result`: a script gets an
    /// `Err` as an error at the `for`, as from a function.
    ///
    /// An entry can be a tuple of 2 or 3 values, as in `for name, size in shelf do`:
    ///
    /// ```
    /// use neoc_module::{Item, Methods, Module, Object, ScriptObject};
    ///
    /// struct Basket(std::collections::BTreeMap<Item, Item>);
    ///
    /// impl<'a> IntoIterator for &'a Basket {
    ///     type Item = (&'a Item, &'a Item);
    ///     type IntoIter = std::collections::btree_map::Iter<'a, Item, Item>;
    ///
    ///     fn into_iter(self) -> Self::IntoIter {
    ///         self.0.iter()
    ///     }
    /// }
    ///
    /// impl ScriptObject for Basket {
    ///     const NAME: &'static str = "Basket";
    ///
    ///     fn methods(methods: Methods<Self>) -> Methods<Self> {
    ///         methods.iterable(|(name, size): (&Item, &Item)| (name.clone(), size.clone()))
    ///     }
    /// }
    ///
    /// neoc_module::export!(|| Module::new().function("open", || Object::new(Basket(Default::default()))));
    /// # assert!(!neoc_module_v2().is_null());
    /// ```
    ///
    /// An object can be an entry, but not one of the values of a tuple:
    ///
    /// ```compile_fail
    /// # use neoc_module::{Methods, Object, ScriptObject};
    /// # struct Basket(Vec<String>);
    /// # struct Fruit;
    /// # impl ScriptObject for Fruit {
    /// #     const NAME: &'static str = "Fruit";
    /// # }
    /// # impl<'a> IntoIterator for &'a Basket {
    /// #     type Item = &'a String;
    /// #     type IntoIter = std::slice::Iter<'a, String>;
    /// #     fn into_iter(self) -> Self::IntoIter { self.0.iter() }
    /// # }
    /// impl ScriptObject for Basket {
    ///     const NAME: &'static str = "Basket";
    ///
    ///     fn methods(methods: Methods<Self>) -> Methods<Self> {
    ///         methods.iterable(|name: &String| (name.clone(), Object::new(Fruit)))
    ///     }
    /// }
    /// # neoc_module::Module::new().function("open", || neoc_module::Object::new(Basket(Vec::new()))).into_libraries();
    /// ```
    ///
    /// Luau ends a loop at `nil`, so the first or only value of an entry cannot be one. A function that returns an `Option`,
    /// [`Data`](crate::Data) or `()` does not compile, nor one with such a first value in a tuple, nor an `Option` of a tuple. The later
    /// values of a tuple can be `nil`. An [`Item`](crate::Item) is never `nil`, but an `Option` of one can be:
    ///
    /// ```compile_fail
    /// # use neoc_module::{Item, Methods, ScriptObject};
    /// # struct Basket(Vec<Item>);
    /// # impl<'a> IntoIterator for &'a Basket {
    /// #     type Item = &'a Item;
    /// #     type IntoIter = std::slice::Iter<'a, Item>;
    /// #     fn into_iter(self) -> Self::IntoIter { self.0.iter() }
    /// # }
    /// impl ScriptObject for Basket {
    ///     const NAME: &'static str = "Basket";
    ///
    ///     fn methods(methods: Methods<Self>) -> Methods<Self> {
    ///         methods.iterable(|item: &Item| Some(item.clone()))
    ///     }
    /// }
    /// # neoc_module::Module::new().function("open", || neoc_module::Object::new(Basket(Vec::new()))).into_libraries();
    /// ```
    ///
    /// ```compile_fail
    /// # use neoc_module::{Methods, ScriptObject};
    /// # struct Basket(Vec<String>);
    /// # impl<'a> IntoIterator for &'a Basket {
    /// #     type Item = &'a String;
    /// #     type IntoIter = std::slice::Iter<'a, String>;
    /// #     fn into_iter(self) -> Self::IntoIter { self.0.iter() }
    /// # }
    /// impl ScriptObject for Basket {
    ///     const NAME: &'static str = "Basket";
    ///
    ///     fn methods(methods: Methods<Self>) -> Methods<Self> {
    ///         methods.iterable(|name: &String| name.strip_prefix('a').map(str::to_owned))
    ///     }
    /// }
    /// # neoc_module::Module::new().function("open", || neoc_module::Object::new(Basket(Vec::new()))).into_libraries();
    /// ```
    ///
    /// ```compile_fail
    /// # use neoc_module::{Data, Methods, ScriptObject};
    /// # struct Basket(Vec<String>);
    /// # impl<'a> IntoIterator for &'a Basket {
    /// #     type Item = &'a String;
    /// #     type IntoIter = std::slice::Iter<'a, String>;
    /// #     fn into_iter(self) -> Self::IntoIter { self.0.iter() }
    /// # }
    /// impl ScriptObject for Basket {
    ///     const NAME: &'static str = "Basket";
    ///
    ///     fn methods(methods: Methods<Self>) -> Methods<Self> {
    ///         methods.iterable(|_: &String| Data::Nothing)
    ///     }
    /// }
    /// # neoc_module::Module::new().function("open", || neoc_module::Object::new(Basket(Vec::new()))).into_libraries();
    /// ```
    ///
    /// ```compile_fail
    /// # use neoc_module::{Methods, ScriptObject};
    /// # struct Basket(Vec<String>);
    /// # impl<'a> IntoIterator for &'a Basket {
    /// #     type Item = &'a String;
    /// #     type IntoIter = std::slice::Iter<'a, String>;
    /// #     fn into_iter(self) -> Self::IntoIter { self.0.iter() }
    /// # }
    /// impl ScriptObject for Basket {
    ///     const NAME: &'static str = "Basket";
    ///
    ///     fn methods(methods: Methods<Self>) -> Methods<Self> {
    ///         methods.iterable(|_: &String| ())
    ///     }
    /// }
    /// # neoc_module::Module::new().function("open", || neoc_module::Object::new(Basket(Vec::new()))).into_libraries();
    /// ```
    ///
    /// ```compile_fail
    /// # use neoc_module::{Methods, ScriptObject};
    /// # struct Basket(Vec<String>);
    /// # impl<'a> IntoIterator for &'a Basket {
    /// #     type Item = &'a String;
    /// #     type IntoIter = std::slice::Iter<'a, String>;
    /// #     fn into_iter(self) -> Self::IntoIter { self.0.iter() }
    /// # }
    /// impl ScriptObject for Basket {
    ///     const NAME: &'static str = "Basket";
    ///
    ///     fn methods(methods: Methods<Self>) -> Methods<Self> {
    ///         methods.iterable(|name: &String| (name.strip_prefix('a').map(str::to_owned), 1.0))
    ///     }
    /// }
    /// # neoc_module::Module::new().function("open", || neoc_module::Object::new(Basket(Vec::new()))).into_libraries();
    /// ```
    ///
    /// ```compile_fail
    /// # use neoc_module::{Methods, ScriptObject};
    /// # struct Basket(Vec<String>);
    /// # impl<'a> IntoIterator for &'a Basket {
    /// #     type Item = &'a String;
    /// #     type IntoIter = std::slice::Iter<'a, String>;
    /// #     fn into_iter(self) -> Self::IntoIter { self.0.iter() }
    /// # }
    /// impl ScriptObject for Basket {
    ///     const NAME: &'static str = "Basket";
    ///
    ///     fn methods(methods: Methods<Self>) -> Methods<Self> {
    ///         methods.iterable(|name: &String| Some((name.clone(), 1.0)))
    ///     }
    /// }
    /// # neoc_module::Module::new().function("open", || neoc_module::Object::new(Basket(Vec::new()))).into_libraries();
    /// ```
    ///
    /// # Panics
    /// The module that has this type panics when it is made if this is there twice.
    pub fn iterable<F, R>(mut self, give: F) -> Self
    where
        for<'a> &'a T: IntoIterator,
        F: for<'a> Fn(<&'a T as IntoIterator>::Item) -> R + Sync + 'static,
        R: for<'call> Outcome<During<'call> = R> + 'static,
    {
        const {
            assert!(
                kind::can_be_entry(R::KIND),
                "an entry of a loop has 3 values at most, and the first cannot be `nil`, where Luau would end it: not an `Option`, `Data` or `()`, and no `Option` of a tuple. Of several values, none can be an object"
            );
        }
        forget_function(give);
        assert!(
            self.methods
                .iter()
                .all(|method| method.flags & flag::STARTS_LOOP == 0),
            "'{}' has `iterable` twice",
            T::NAME
        );
        self.methods.push(Described {
            // Scripts see neither of the two methods of a loop.
            name: "__iter",
            parameters: &[kind::OBJECT],
            types: const { &[Some(TypeOf::of::<T>())] },
            result: kind::OBJECT,
            result_type: Some(TypeOf::of_iterator::<T, F, R>()),
            listed: &[],
            listed_types: &[],
            flags: flag::STARTS_LOOP,
            call: start_loop::<T>,
        });
        self
    }
}

/// Rust's iterator over a `T`. It borrows from a value in a `Box`, which the lifetime cannot say.
type Iteration<T> = <&'static T as IntoIterator>::IntoIter;

/// Stands for the type of objects that the iterators of a `T` are.
struct IteratorOf<T>(PhantomData<T>);

/// What `neoc` calls to start a loop: a [`Call`](interface::Call).
///
/// # Safety
/// The argument must be an object of the type `T`, which nothing changes or frees until the iterator that this returns is freed.
unsafe extern "C" fn start_loop<T: 'static>(arguments: *const Payload, result: *mut Returned)
where
    for<'a> &'a T: IntoIterator,
{
    let returned = catch_panic(|| {
        // SAFETY: as above. `neoc` keeps the promise, so the object is there for as long as the iterator.
        let value: &'static T = unsafe { &*(*arguments).object.cast::<T>() };
        let iterator = Box::into_raw(Box::new(value.into_iter()));
        let object = iterator.cast();
        plain(kind::OBJECT, Payload { object })
    });
    // SAFETY: `neoc` passes room for the result.
    unsafe { result.write(returned) };
}

/// What `neoc` calls for each step of a loop: a [`Call`](interface::Call).
///
/// # Safety
/// The argument must be an iterator that [`start_loop`] has returned, which nothing else uses, and [`forget_function`] must have
/// been called with an `F`.
unsafe extern "C" fn next_entry<T: 'static, F, R>(arguments: *const Payload, result: *mut Returned)
where
    for<'a> &'a T: IntoIterator,
    F: for<'a> Fn(<&'a T as IntoIterator>::Item) -> R + 'static,
    R: for<'call> Outcome<During<'call> = R>,
{
    let returned = catch_panic(|| {
        // SAFETY: as above.
        let iterator = unsafe { &mut *(*arguments).object.cast::<Iteration<T>>() };
        match iterator.next() {
            // SAFETY: as above.
            Some(entry) => R::give(unsafe { forgotten_function::<F>() }(entry)),
            None => plain(kind::NOTHING, Payload { unsigned: 0 }),
        }
    });
    // SAFETY: `neoc` passes room for the result.
    unsafe { result.write(returned) };
}

/// The type of objects that the iterators of a `T` are, with the method for the next entry.
fn describe_iterator<T: ScriptObject, F, R>() -> DescribedType
where
    for<'a> &'a T: IntoIterator,
    F: for<'a> Fn(<&'a T as IntoIterator>::Item) -> R + 'static,
    R: for<'call> Outcome<During<'call> = R> + 'static,
{
    DescribedType {
        of: TypeOf::of_iterator::<T, F, R>(),
        // It is there until the process ends, as all of the library, which is made once.
        name: format!("{} iterator", T::NAME).leak(),
        methods: vec![Described {
            name: "__next",
            parameters: &[kind::OBJECT_TO_CHANGE],
            types: const { &[Some(TypeOf::of_iterator::<T, F, R>())] },
            result: R::KIND,
            result_type: R::TYPE,
            // An entry is never listed.
            listed: &[],
            listed_types: &[],
            flags: flag::NEXT,
            call: next_entry::<T, F, R>,
        }],
        free: free::<Iteration<T>>,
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

    /// Of the iterators of a `T`, which is the same type for every `F`: a type has `iterable` once.
    const fn of_iterator<T: ScriptObject, F, R>() -> Self
    where
        for<'a> &'a T: IntoIterator,
        F: for<'a> Fn(<&'a T as IntoIterator>::Item) -> R + 'static,
        R: for<'call> Outcome<During<'call> = R> + 'static,
    {
        Self {
            id: TypeId::of::<IteratorOf<T>>,
            name: type_name::<IteratorOf<T>>,
            describe: describe_iterator::<T, F, R>,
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

impl<T: ScriptObject> Single for Object<T> {}

impl<T: ScriptObject> Value for Object<T> {
    type During<'call> = Self;
    const KIND: u32 = kind::OBJECT;
    const TYPE: Option<TypeOf> = Some(TypeOf::of::<T>());
    const FREE_OBJECT: Option<unsafe extern "C" fn(*mut c_void)> = Some(free::<T>);

    fn give(value: Self) -> Returned {
        let object = Box::into_raw(Box::new(value.into_inner())).cast();
        plain(<Self as Value>::KIND, Payload { object })
    }
}

impl<T: ScriptObject> Value for Option<Object<T>> {
    type During<'call> = Self;
    const KIND: u32 = kind::OPTIONAL_OBJECT;
    const TYPE: Option<TypeOf> = Some(TypeOf::of::<T>());
    const FREE_OBJECT: Option<unsafe extern "C" fn(*mut c_void)> = Some(free::<T>);

    fn give(value: Self) -> Returned {
        let object = value.map_or(ptr::null_mut(), |value| {
            Box::into_raw(Box::new(value.into_inner())).cast()
        });
        plain(<Self as Value>::KIND, Payload { object })
    }
}
