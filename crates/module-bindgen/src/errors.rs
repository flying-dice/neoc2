//! Finds out which code a script gets when a function fails.

use rustdoc_types::{Attribute, Function, Impl, Item, ItemEnum, Type as SourceType};

use crate::{
    crates::{Crates, Place, last_segment, members},
    plan::{ErrorCode, Missing},
    types::{Meanings, Named, OwnValue, Reader, Type},
};

/// The code of an error. rustc has to say whether the type implements `Error`, and whether anybody can
/// call `kind()`.
pub fn code(crates: &Crates, error: &Named) -> Result<ErrorCode, Missing> {
    if OwnValue::of(error).is_some() {
        return Err(Missing::ErrorValues);
    }
    let place = error.place.ok_or(Missing::Description)?;
    for method in kind_methods(crates, place) {
        if let Some(output) = &method.sig.output
            && is_name(crates, place.krate, output)?
        {
            return Ok(ErrorCode::Kind);
        }
    }
    Ok(code_of_type(error))
}

/// The code of every error that has no `kind()` to ask.
pub fn code_of_type(error: &Named) -> ErrorCode {
    ErrorCode::Fixed(snake_case(last_segment(&error.path)))
}

/// The functions `kind` that a type has of its own, not by a trait. A generic type can have one for
/// each type of value.
fn kind_methods(crates: &Crates, error: Place) -> impl Iterator<Item = &Function> {
    let own = implementations(crates, error).filter(|(_, block)| block.trait_.is_none());
    let items = own.flat_map(|(_, block)| &block.items);
    let items = items.map(move |&id| crates.item(Place { id, ..error }));
    items.filter_map(|item| match &item.inner {
        ItemEnum::Function(function) if item.name.as_deref() == Some("kind") => Some(function),
        _ => None,
    })
}

/// Whether what `kind()` returns says by a name what went wrong: a text, or an enum whose `Debug`
/// prints the names of its variants, as only a derived one is sure to do.
fn is_name(crates: &Crates, krate: usize, output: &SourceType) -> Result<bool, Missing> {
    let mut output = Reader::new(crates, krate, Meanings::new()).read(output);
    if let Type::Reference { to, .. } = output {
        output = *to;
    }
    match output {
        Type::Primitive(name) => Ok(name == "str"),
        Type::Named(named) if named.is_text() => Ok(true),
        Type::Named(named) => {
            let place = named.place.ok_or(Missing::Description)?;
            Ok(matches!(crates.item(place).inner, ItemEnum::Enum(_))
                && derives_debug(crates, place))
        }
        Type::Undescribed => Err(Missing::Description),
        _ => Ok(false),
    }
}

fn derives_debug(crates: &Crates, of: Place) -> bool {
    implementations(crates, of).any(|(item, block)| {
        let of_trait = block.trait_.as_ref();
        let summary = of_trait.and_then(|path| crates.summary(of.krate, path.id));
        item.attrs.contains(&Attribute::AutomaticallyDerived)
            && summary.is_some_and(|summary| summary.path == ["core", "fmt", "Debug"])
    })
}

fn implementations(crates: &Crates, of: Place) -> impl Iterator<Item = (&Item, &Impl)> {
    let blocks = members(&crates.item(of).inner).implementations.iter();
    let blocks = blocks.map(move |&id| crates.item(Place { id, ..of }));
    blocks.filter_map(|item| match &item.inner {
        ItemEnum::Impl(block) => Some((item, block)),
        _ => None,
    })
}

/// `ParseFloatError` becomes `parse_float_error`, and `IOError` becomes `io_error`.
fn snake_case(name: &str) -> String {
    let letters: Vec<char> = name.chars().collect();
    let mut snake = String::new();
    for (index, letter) in letters.iter().enumerate() {
        let after_small = index > 0 && !letters[index - 1].is_uppercase();
        let before_small = letters
            .get(index + 1)
            .is_some_and(|next| next.is_lowercase());
        if index > 0 && letter.is_uppercase() && (after_small || before_small) {
            snake.push('_');
        }
        snake.extend(letter.to_lowercase());
    }
    snake
}
