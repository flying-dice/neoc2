//! Which items a script finds, and under which paths.
#![feature(insides)]

pub use base::{insides, primitive, stability, text};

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

/// Not even Rust knows which `function` and which `module` the `*` bring, so nobody can use these names.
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

/// `behind::one` has two public names, but next to each stands one of `in_the_way`. So it has no line, and each
/// module only has the other function of `in_the_way`.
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

/// In the alphabet, `type` comes after `sun`. In Rust source it is `r#type`, which would come before.
pub mod keyword {
    pub use self::hidden::shines as sun;
    pub use self::hidden::shines as r#type;

    mod hidden {
        pub fn shines() {}
    }
}

/// What is inside a module is listed under the one of its names that comes first in the alphabet.
pub mod two_names {
    pub use self::longer::module as b;
    pub use self::longer::module as a;

    pub mod longer {
        pub mod module {
            pub fn inside() {}
        }
    }
}

/// Rust knows a function from a module or a type, but a Luau table does not. So the functions need another
/// path.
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
    /// Only `base` can use their constructors, so in Rust each name is a type and a function here. In Luau, the
    /// type gets the name, and the function its path in `functions`.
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

/// What the module names itself hides the constructor of a variant that `*` brings, so Rust calls the functions.
/// The variants keep their names as such, and have lines too.
pub mod hides_variants {
    pub use self::Shape::*;

    pub enum Shape {
        Circle,
        Square(f64),
        Cube(f64),
    }
    /// Has the types of the variant, so only what the path leads to shows that a binding would call the wrong one.
    #[expect(non_snake_case)]
    pub fn Cube(_: f64) -> Shape {
        Shape::Circle
    }
    #[expect(non_snake_case)]
    pub fn Circle() -> u32 {
        1
    }
    #[expect(non_snake_case)]
    pub fn Square() -> u32 {
        4
    }
}

/// The variant has a name, though its type has none.
pub mod variant_of_a_nameless_type {
    pub use self::hidden::Shape::Square;

    mod hidden {
        pub enum Shape {
            Square { side: f64 },
        }
    }
}

/// `as _` gives no name.
pub mod nameless {
    pub use self::hidden::OnlyForItsMethods as _;

    mod hidden {
        pub trait OnlyForItsMethods {}
    }
}

pub mod like_a_method {
    pub use base::bool::count;
}

pub use base as whole_crate;
pub extern crate self as itself;

pub mod renamed {
    pub use crate::reachable as nought;
    pub use crate::reachable as end;
    pub use base as used_crate;
}
