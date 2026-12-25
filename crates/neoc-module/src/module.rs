use std::{any::TypeId, ffi::c_void, mem};

use crate::{
    interface::{self, Call, Library, List, Text, Type},
    typed::{self, TypeOf},
};

/// The functions that scripts get, by their names, modules inside this one, and types whose values scripts hold.
#[derive(Default)]
pub struct Module {
    functions: Vec<Function>,
    modules: Vec<(&'static str, Self)>,
    types: Vec<ObjectType>,
}

struct Function {
    name: &'static str,
    parameters: &'static [TypeOf],
    result: TypeOf,
    call: Call,
}

struct ObjectType {
    id: TypeId,
    name: &'static str,
    methods: Vec<Function>,
    drop: unsafe extern "C" fn(*mut c_void),
}

impl Module {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an ordinary Rust function.
    ///
    /// It takes up to 8 arguments: `f64`, `bool`, `&str`, `&[u8]`, whole numbers of up to 64 bits, and [`Data`](crate::Data) for
    /// tables and what can be left out. It returns nothing, one of these, `String`, `Vec<u8>`, a `Vec` of `String` or `Vec<u8>`, an
    /// `Option` of `f64`, `bool`, a text or `Data`, or a `Result` of one of these with an error that implements
    /// [`ErrorCode`](crate::ErrorCode). Values of [your own types](Self::object) work too. A script that passes something else gets
    /// an error, as it does for an `Err`, and for a panic.
    ///
    /// It can run on several threads at once. A closure must name the types of its arguments, and cannot capture anything:
    ///
    /// ```compile_fail
    /// let captured = 1.0;
    /// neoc_module::Module::new().function("get", move || captured);
    /// ```
    ///
    /// A text is only there during the call:
    ///
    /// ```compile_fail
    /// fn keep(text: &'static str) {}
    /// neoc_module::Module::new().function("keep", keep);
    /// ```
    pub fn function<F, Arguments, R>(mut self, name: &'static str, function: F) -> Self
    where
        F: for<'call> typed::Function<'call, Arguments, R> + Sync + 'static,
    {
        self.functions.push(describe(name, function));
        self
    }

    /// Names a type of your own, so that functions can give its values to scripts as [`Object`](crate::Object). A script calls
    /// the functions of `methods` as `basket:put("pear")`: the object is their first argument.
    ///
    /// ```
    /// use neoc_module::{Module, Object};
    ///
    /// struct Basket(Vec<String>);
    ///
    /// fn basket() -> Object<Basket> {
    ///     Object::new(Basket(Vec::new()))
    /// }
    ///
    /// fn put(basket: &mut Basket, fruit: &str) {
    ///     basket.0.push(fruit.to_owned());
    /// }
    ///
    /// fn count(basket: &Basket) -> usize {
    ///     basket.0.len()
    /// }
    ///
    /// neoc_module::export!(|| {
    ///     let methods = Module::new().function("put", put).function("count", count);
    ///     Module::new().function("basket", basket).object::<Basket>("Basket", methods)
    /// });
    /// # assert!(!neoc_module_v1().is_null());
    /// ```
    ///
    /// # Panics
    /// If `methods` has more than functions, or if the type has a name already.
    pub fn object<T: Send + 'static>(mut self, name: &'static str, methods: Self) -> Self {
        assert!(
            methods.modules.is_empty() && methods.types.is_empty(),
            "the methods of `{name}` can only be functions"
        );
        self.add_type(ObjectType {
            id: TypeId::of::<T>(),
            name,
            methods: methods.functions,
            drop: typed::drop_object::<T>,
        });
        self
    }

    fn add_type(&mut self, new: ObjectType) {
        let mut types = self.types.iter();
        if let Some(known) = types.find(|known| known.id == new.id) {
            panic!("`{}` and `{}` are the same type", known.name, new.name);
        }
        self.types.push(new);
    }

    /// Adds a module, which scripts get as a table in this one.
    ///
    /// # Panics
    /// If both name the same type of object.
    pub fn module(mut self, name: &'static str, mut module: Self) -> Self {
        for inner in mem::take(&mut module.types) {
            self.add_type(inner);
        }
        self.modules.push((name, module));
        self
    }

    /// For [`export`](crate::export). It stays there until the process ends.
    ///
    /// # Panics
    /// If a function takes or returns an object of a type without a name.
    #[doc(hidden)]
    pub fn into_library(mut self) -> &'static Library {
        let types = mem::take(&mut self.types);
        let count = types.len();
        // The methods of one type can take objects of another, so each has its place before any is written.
        let places = Box::leak(Box::<[interface::ObjectType]>::new_uninit_slice(count));
        let places: *mut interface::ObjectType = places.as_mut_ptr().cast();
        let place = |index| places.wrapping_add(index);
        let known: Vec<_> = types.iter().map(|of| of.id).collect();
        let known = |id: TypeId| known.iter().position(|known| *known == id).map(place);
        for (index, of) in types.into_iter().enumerate() {
            let described = interface::ObjectType {
                name: text(of.name),
                methods: into_functions(of.methods, &known),
                flags: 0,
                drop: of.drop,
            };
            // SAFETY: there are as many places as types, and nobody else has them yet.
            unsafe { place(index).write(described) };
        }
        Box::leak(Box::new(Library {
            module: into_interface("", self, &known),
            types: List {
                first: places,
                count,
            },
        }))
    }
}

fn describe<F, Arguments, R>(name: &'static str, function: F) -> Function
where
    F: for<'call> typed::Function<'call, Arguments, R> + Sync + 'static,
{
    typed::forget(function);
    // The function takes any lifetime, so it cannot keep an argument that is only there for a call.
    Function {
        name,
        parameters: <F as typed::Function<'static, Arguments, R>>::PARAMETERS,
        result: <F as typed::Function<'static, Arguments, R>>::RESULT,
        call: <F as typed::Function<'static, Arguments, R>>::call,
    }
}

/// Where a type of object is described.
type Known<'a> = dyn Fn(TypeId) -> Option<*mut interface::ObjectType> + 'a;

fn into_interface(name: &'static str, module: Module, known: &Known<'_>) -> interface::Module {
    let modules = module.modules.into_iter();
    let modules: Vec<_> = modules
        .map(|(name, module)| into_interface(name, module, known))
        .collect();
    interface::Module {
        name: text(name),
        functions: into_functions(module.functions, known),
        modules: List::new(modules.leak()),
    }
}

fn into_functions(functions: Vec<Function>, known: &Known<'_>) -> List<interface::Function> {
    let into_interface = |function: Function| {
        let into_type = |of: &TypeOf| match *of {
            TypeOf::Plain(kind) => Type::plain(kind),
            TypeOf::Object(kind, id, rust_name) => Type {
                kind,
                object: known(id).unwrap_or_else(|| {
                    let (rust_name, name) = (rust_name(), function.name);
                    panic!("`{name}` needs a name for `{rust_name}`, from `Module::object`")
                }),
            },
        };
        let parameters: Vec<_> = function.parameters.iter().map(into_type).collect();
        interface::Function {
            name: text(function.name),
            parameters: List::new(parameters.leak()),
            result: into_type(&function.result),
            flags: 0,
            call: function.call,
        }
    };
    let functions: Vec<_> = functions.into_iter().map(into_interface).collect();
    List::new(functions.leak())
}

fn text(text: &'static str) -> Text {
    List::new(text.as_bytes())
}

/// Makes this library a native module: `export!(function)`, with a function that returns the [`Module`]. Once in a library.
#[macro_export]
macro_rules! export {
    ($module:expr) => {
        // The name is `interface::ENTRY`.
        #[unsafe(no_mangle)]
        pub extern "C" fn neoc_module_v1() -> *const $crate::interface::Library {
            static LIBRARY: ::std::sync::OnceLock<&$crate::interface::Library> =
                ::std::sync::OnceLock::new();
            let library = ::std::panic::catch_unwind(|| {
                *LIBRARY.get_or_init(|| $crate::Module::into_library(($module)()))
            });
            match library {
                Ok(library) => library,
                // A panic must not leave this function. Rust has printed it, and `neoc` refuses a library without a module.
                Err(panic) => {
                    $crate::drop_panic(panic);
                    ::std::ptr::null()
                }
            }
        }
    };
}
