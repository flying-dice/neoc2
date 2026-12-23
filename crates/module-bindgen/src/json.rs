//! Searches parts of a description as JSON. Types can be nested in types, bounds and signatures in a
//! dozen ways, but in rustdoc's JSON all of them look alike.

use std::collections::HashMap;

use rustdoc_types::{GenericParamDefKind, Id, Impl, ItemEnum, TypeAlias};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::crates::Crates;

pub fn json(part: &impl Serialize) -> Value {
    serde_json::to_value(part).expect("it was JSON before")
}

/// Whether a field anywhere in here is one of those that are looked for. What is `below` the fields
/// with these names is left out.
pub fn has_field(json: &Value, below: &[&str], is_it: &impl Fn(&str, &Value) -> bool) -> bool {
    match json {
        Value::Object(fields) => fields.iter().any(|(name, value)| {
            is_it(name, value) || !below.contains(&name.as_str()) && has_field(value, below, is_it)
        }),
        Value::Array(values) => values.iter().any(|value| has_field(value, below, is_it)),
        _ => false,
    }
}

/// What `Self` stands for in this `impl` block, for [`with_meanings`].
pub fn meaning_of_self(implementation: Option<&Impl>) -> HashMap<String, Value> {
    let itself = implementation.map(|block| ("Self".to_owned(), json(&block.for_)));
    itself.into_iter().collect()
}

/// Puts types in the place of the type parameters that stand for them.
pub fn with_meanings(json: Value, meanings: &HashMap<String, Value>) -> Value {
    if let Some(name) = json["generic"].as_str()
        && let Some(meaning) = meanings.get(name)
    {
        return meaning.clone();
    }
    map_inside(json, |inside| with_meanings(inside, meanings))
}

/// Puts the type that it stands for in the place of every alias. In `ItemOf<I>`, one can hide that
/// `I` is only in there as `I::Item`.
pub fn without_aliases(crates: &Crates, krate: usize, json: Value) -> Value {
    let json = map_inside(json, |inside| without_aliases(crates, krate, inside));
    let path = &json["resolved_path"];
    let place = Id::deserialize(&path["id"]).map(|id| crates.resolve(krate, id));
    let Ok(Some(place)) = place else {
        return json;
    };
    let ItemEnum::TypeAlias(alias) = &crates.item(place).inner else {
        return json;
    };
    let meanings = meanings_in_alias(alias, &path["args"]["angle_bracketed"]["args"]);
    let type_ = without_aliases(crates, place.krate, self::json(&alias.type_));
    with_meanings(type_, &meanings)
}

/// What the type parameters of an alias stand for. One with a default need not be written, and then no
/// parameter of a function is behind it.
fn meanings_in_alias(alias: &TypeAlias, arguments: &Value) -> HashMap<String, Value> {
    let parameters = alias.generics.params.iter().filter_map(|parameter| {
        let is_type = matches!(parameter.kind, GenericParamDefKind::Type { .. });
        is_type.then(|| parameter.name.clone())
    });
    let arguments = arguments.as_array().into_iter().flatten();
    let types = arguments.filter_map(|argument| argument.get("type").cloned());
    parameters.zip(types).collect()
}

fn map_inside(json: Value, change: impl Fn(Value) -> Value) -> Value {
    match json {
        Value::Object(fields) => {
            let fields = fields.into_iter();
            fields.map(|(name, value)| (name, change(value))).collect()
        }
        Value::Array(values) => values.into_iter().map(change).collect(),
        other => other,
    }
}
