//! Which items a script finds, and under which paths: one public item of each case that the rules tell apart,
//! or rustc for them.
#![feature(cfg_version, doc_cfg, insides)]

pub use base::{insides, primitive, stability, text};
/// The file that explains this one is not given to the bindgen.
pub use std::mem::swap;

/// The tests describe the crate with the features `on` and `off`, but compile it with `on` only.
pub mod features {
    #[cfg(feature = "on")]
    #[doc(cfg(feature = "on"))]
    pub fn is_on() {}

    #[cfg(feature = "off")]
    #[doc(cfg(feature = "off"))]
    pub fn is_off() {}

    /// rustc is not asked about this one, but no text implements `Error`.
    #[cfg(feature = "off")]
    pub fn is_off_and_fails_with_a_text() -> Result<(), &'static str> {
        Ok(())
    }

    /// Not every crate tells the condition.
    #[cfg(feature = "off")]
    pub mod module_that_is_off {
        pub fn inside() {}
        pub struct Object;
        /// # Safety
        /// None.
        pub unsafe fn unsafe_function() {}
    }

    /// The compiled crate has it too, but for itself.
    #[cfg(feature = "off")]
    pub struct Guarded;
    #[cfg(not(feature = "off"))]
    pub struct Guarded;
    impl Guarded {
        #[cfg(feature = "off")]
        pub fn is_private() -> bool {
            true
        }
        #[cfg(not(feature = "off"))]
        #[expect(dead_code)]
        fn is_private() -> bool {
            true
        }
    }

    /// Only the modules are always there.
    pub mod name {}
    #[cfg(feature = "off")]
    pub fn name() {}
    pub mod module_or_constant {}
    #[cfg(feature = "off")]
    #[expect(non_upper_case_globals)]
    pub const module_or_constant: u32 = 0;

    /// Only the functions are always there.
    #[cfg(feature = "off")]
    pub mod module_or_function {
        pub fn inside() {}
    }
    pub fn module_or_function() {}
    #[cfg(feature = "off")]
    pub struct TypeOrFunction {}
    #[expect(non_snake_case)]
    pub fn TypeOrFunction() {}
    #[cfg(feature = "off")]
    pub enum EnumOrFunction {}
    #[expect(non_snake_case)]
    pub fn EnumOrFunction() {}

    pub struct Always;

    impl Always {
        #[cfg(feature = "off")]
        pub fn is_off(_: impl ToString) {}
        /// No script can call this one, so only its path is asked about.
        #[cfg(feature = "off")]
        pub fn is_off_and_a_method(&self) {}
        #[cfg(feature = "off")]
        pub const IS_OFF: u32 = 0;
    }

    pub trait AlwaysATrait {
        #[cfg(feature = "off")]
        fn is_off(&self);
        fn is_on(&self);
        #[cfg(feature = "off")]
        const IS_OFF: u32;
        const IS_ON: u32;
        #[cfg(feature = "off")]
        type IsOff;
        type IsOn;
    }

    /// There is no path to a field in source, but rustc knows which ones a type has.
    pub struct WithFields<T> {
        #[cfg(feature = "off")]
        pub is_off: u32,
        pub is_on: T,
    }
    pub struct WithNumbers(pub u32, #[cfg(feature = "off")] pub u32);
    pub union OneField {
        #[cfg(feature = "off")]
        pub is_off: u32,
        pub is_on: u32,
    }
    pub enum InAVariant {
        Fields {
            #[cfg(feature = "off")]
            is_off: u32,
            is_on: u32,
        },
        #[cfg(feature = "off")]
        IsOff { inside: u32 },
    }

    #[cfg(feature = "on")]
    #[doc(cfg(feature = "on"))]
    impl Always {
        #[doc(cfg(windows))]
        pub fn is_on() {}
    }

    /// rustdoc writes `1.0.0` for this.
    #[doc(cfg(version("1.0")))]
    pub fn condition_that_rustc_cannot_read() {}
}

#[macro_export]
macro_rules! nothing {
    () => {};
}

mod private {
    pub fn reachable() {}
    pub enum Direction {
        Up { steps: u32 },
    }
    pub mod looks_back {
        pub use super::super::private_loop;
    }
}
pub use private::*;

pub mod directions {
    pub use crate::private::Direction::*;
}

/// Modules that offer each other.
pub mod private_loop {
    pub use crate::private::looks_back;
}

/// `inner` takes over what is around it, and that takes over `inner`.
pub mod glob_back {
    pub mod inner {
        pub use super::*;
        pub fn inside() {}
    }
    pub use self::inner::*;
    pub fn around() {}
}

/// Not even Rust knows which `function` and which `module` the `*` bring.
pub mod twice {
    pub use self::{first::*, second::*};

    pub mod first {
        pub fn function() {}
        pub mod module {
            pub fn in_first() {}
        }
    }
    pub mod second {
        pub fn function() {}
        pub mod module {
            pub fn in_second() {}
        }
        /// Only the way through `twice` is ambiguous.
        pub use self::module as renamed;
    }
}

/// Rust does not know which `name` and which `Shape` are meant, but only among the modules and types or
/// among the values. The others can be used.
pub mod twice_in_one_namespace {
    pub use self::{first::*, second::*};

    mod first {
        pub mod name {}
        pub fn name() {}

        pub use std::println as also_a_macro;
        pub fn also_a_macro() {}

        pub struct Shape {}
        impl Shape {
            pub fn count() -> u32 {
                0
            }
        }
        #[expect(non_snake_case)]
        pub fn Shape<T: ToString>(_: T) {}
    }
    mod second {
        pub mod name {}
        pub use std::print as also_a_macro;
        #[expect(non_snake_case)]
        pub fn Shape<T: ToString>(_: T) {}
    }
}

/// Neither path to `behind::one` works, and rustc has a reason for each.
pub mod refused_twice {
    pub mod by_its_name {
        pub use super::{behind::*, in_the_way::*};
    }
    pub mod by_another_name {
        pub use super::{in_the_way::*, renamed::*};
    }

    mod behind {
        pub fn one() {}
    }
    mod renamed {
        pub use super::behind::one as other;
    }
    mod in_the_way {
        pub fn one() {}
        pub fn other() {}
    }
}

/// Two ways to one item are no clash.
pub mod one_item_twice {
    pub use self::{first::*, second::*};

    pub mod first {
        pub fn same() {}
    }
    pub mod second {
        pub use super::first::same;
    }
}

/// Each of two ways to one item is enough, so only the condition that both have must hold.
pub mod either_way {
    #[doc(cfg(feature = "first"))]
    #[doc(cfg(windows))]
    pub use self::first::*;
    #[doc(cfg(feature = "second"))]
    #[doc(cfg(windows))]
    pub use self::second::*;

    mod first {
        pub use super::second::same;
    }
    mod second {
        pub fn same() {}
    }
}

/// Only the function tells the condition, and not the `use`.
pub mod condition_of_the_item {
    pub use self::private::function;

    mod private {
        #[doc(cfg(windows))]
        pub fn function() {}
    }
}

/// The way without a condition leads through more `*`, and `same` arrives by it when all have the name.
pub mod late_way {
    pub use self::both::*;

    mod both {
        #[doc(cfg(windows))]
        pub use super::source::*;
        pub use super::first::*;
    }
    mod first {
        pub use super::second::*;
    }
    mod second {
        pub use super::third::*;
    }
    mod third {
        pub use super::source::*;
    }
    mod source {
        pub fn same() {}
    }
}

/// What is inside a module is listed under the first of its names.
pub mod two_names {
    pub use self::longer::module as b;
    pub use self::longer::module as a;

    pub mod longer {
        pub mod module {
            pub fn inside() {}
        }
    }
}

/// Rust knows a function from a module or a type, but a Luau table does not. So neither name is hidden,
/// and the functions need another path.
pub mod function_and_table {
    pub use self::functions::*;

    pub mod functions {
        pub fn name() {}
        #[expect(non_snake_case)]
        pub fn Type() {}
    }
    pub mod name {
        pub fn inside() {}
    }
    pub struct Type<T> {
        pub value: T,
    }
}

/// What the module names itself hides what `*` brings, so this is no clash.
pub mod hidden_by_public {
    pub use self::functions::*;

    pub mod functions {
        pub fn name() {}
    }
    pub fn name() {}
}

/// What the module has for itself hides what `*` brings, so nobody else can use these names here.
pub mod hidden_by_private {
    pub use self::functions::*;
    #[expect(unused_imports)]
    use std::{mem as only_a_module, mem::take as private_use};

    pub mod functions {
        pub fn private() {}
        pub fn private_use() {}
        /// Hidden, but the function is not.
        pub mod only_a_module {}
        pub fn only_a_module() {}
    }
    #[expect(dead_code)]
    fn private() {}
}

/// A constructor is a value, so it hides the function that `*` brings. What has braces has none, so the
/// function is there too.
pub mod hidden_by_constructors {
    pub use self::{
        Shape::{Circle, Cube, Square},
        functions::*,
    };

    #[expect(non_camel_case_types)]
    pub struct unit;
    #[expect(non_camel_case_types)]
    pub struct tuple(pub u8);
    #[expect(non_camel_case_types)]
    pub struct braces {}
    pub enum Shape {
        Circle,
        Square(f64),
        Cube {},
    }
    /// Only `base` can use their constructors, so the functions are here.
    pub use base::text::{Unfinished, Voice};

    #[expect(non_snake_case)]
    pub mod functions {
        pub fn Unfinished() {}
        pub fn Voice() {}
        pub fn unit() {}
        pub fn tuple() {}
        pub fn braces() {}
        pub fn Circle() {}
        pub fn Square() {}
        pub fn Cube() {}
    }
}

/// `as _` gives no name.
pub mod nameless {
    pub use self::hidden::OnlyForItsMethods as _;

    mod hidden {
        pub trait OnlyForItsMethods {}
    }
}

/// Two versions of `prices`, and the file of the new one is given. It does not say which one it is of.
pub mod versions {
    pub use new::price as new_price;
    pub use old::price as old_price;
    pub extern crate old as old_version;

    pub use hashbrown::capacity;
}

/// The file of `std` is not given to the bindgen.
pub mod unresolved {
    /// `swap` is known to be a function and `fs` a module. So the function `swap` is hidden, but not
    /// the function `fs`.
    pub mod name {
        pub use self::local::*;
        pub use std::{fs, mem::swap};

        pub mod local {
            pub fn swap() {}
            pub fn fs() {}
        }
    }
    /// A macro is one wherever it is from.
    pub use std::println;

    /// rustdoc leaves out what is in here, also where another path leads to it.
    #[doc(hidden)]
    pub mod left_out {
        pub mod module {
            pub fn inside() {}
        }
        pub fn name() {}
        pub struct Type {}
    }
    pub use self::left_out::module as without_contents;

    /// rustdoc does not say that this `name` is a function. So it does not hide the module.
    pub mod of_any_kind {
        pub use self::local::*;
        pub use super::left_out::name;

        pub mod local {
            pub mod name {
                pub fn inside() {}
            }
        }
    }

    /// rustdoc does not say that this `Type` is a type, so the function `Type` is listed too. So is `name`
    /// of `local`, which is hidden, and rustc cannot tell us that it calls the other one.
    pub mod of_the_same_name {
        pub use self::local::*;
        pub use super::left_out::{Type, name};

        pub mod local {
            #[expect(non_snake_case)]
            pub fn Type() {}
            pub fn name() {}
        }
    }

    /// What the second `*` brings could have any name. rustc knows.
    pub mod glob {
        pub use self::local::*;
        pub use std::mem::*;

        pub mod local {
            pub fn align_of() {}
            pub fn other() {}
        }
    }
}

pub mod like_a_method {
    pub use base::bool::count;
}

/// rustdoc tells only the names here. The first one is that of another type, and the second one of none.
pub mod renamed_primitives {
    pub use self::names::bool as not_bool;
    pub use self::own_name::truth;
    pub use bool as flag;

    mod names {
        pub use char as bool;
    }
    mod own_name {
        pub use bool as truth;
    }
}

pub extern crate base as whole_crate;
/// The file of this one is not given to the bindgen.
pub extern crate core;
pub extern crate self as itself;

pub mod renamed {
    pub use crate::reachable as nought;
    pub use crate::reachable as end;
    pub use base as used_crate;
    /// Both crates list the primitive type `array`. It has its own name only once, and without this condition.
    #[doc(cfg(feature = "off"))]
    pub use hashbrown as other_crate;
}
