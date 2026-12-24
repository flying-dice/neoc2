//! Finds out which code a script gets when a function fails.

use rustdoc_types::{Function, ItemEnum, Type as SourceType};

use crate::{
    crates::{Crates, Place, last_segment, members},
    modules::is_public,
    plan::{ErrorCode, Missing},
    types::{Meanings, Named, OwnValue, Reader, Type},
};

/// Where the code of an error comes from. rustc has to say whether the type implements `Error`, and
/// whether anybody can call `kind()`.
pub fn code(crates: &Crates, error: &Named) -> Result<ErrorCode, Missing> {
    if OwnValue::of(error).is_some() {
        return Err(Missing::ErrorValues);
    }
    let place = error.place.ok_or(Missing::Description)?;
    let otherwise = snake_case(last_segment(&error.path));
    for method in kind_methods(crates, place) {
        if let Some(output) = &method.sig.output
            && can_be_name(crates, place.krate, output)?
        {
            return Ok(ErrorCode::Kind { otherwise });
        }
    }
    Ok(ErrorCode::Fixed(otherwise))
}

/// The public functions `kind` that a type has of its own, not by a trait. A generic type can have one for
/// each type of value.
fn kind_methods(crates: &Crates, error: Place) -> impl Iterator<Item = &Function> {
    let item = move |&id| crates.item(Place { id, ..error });
    let blocks = members(&crates.item(error).inner).implementations.iter();
    let items = blocks.flat_map(move |id| match &item(id).inner {
        ItemEnum::Impl(block) if block.trait_.is_none() => &block.items[..],
        _ => &[],
    });
    items.map(item).filter_map(|item| match &item.inner {
        ItemEnum::Function(function) if item.name.as_deref() == Some("kind") && is_public(item) => {
            Some(function)
        }
        _ => None,
    })
}

/// Whether what `kind()` returns can say by a name what went wrong: a text, or an enum. An `Option` or a
/// `Result` only says whether there is a name.
fn can_be_name(crates: &Crates, krate: usize, output: &SourceType) -> Result<bool, Missing> {
    let mut output = Reader::new(crates, krate, Meanings::new()).read(output);
    if let Type::Reference { to, .. } = output {
        output = *to;
    }
    match output {
        Type::Primitive(name) => Ok(name == "str"),
        Type::Named(named) => match OwnValue::of(&named) {
            Some(value) => Ok(matches!(value, OwnValue::Text)),
            None => {
                let place = named.place.ok_or(Missing::Description)?;
                Ok(matches!(crates.item(place).inner, ItemEnum::Enum(_)))
            }
        },
        Type::Undescribed => Err(Missing::Description),
        _ => Ok(false),
    }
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
