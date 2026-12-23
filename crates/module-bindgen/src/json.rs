//! Searches parts of a description as JSON. Types can be nested in types, bounds and signatures in a
//! dozen ways, but in rustdoc's JSON all of them look alike.

use std::collections::HashMap;

use rustdoc_types::{GenericParamDefKind, Id, Impl, ItemEnum, TypeAlias};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::crates::Crates;

pub fn to_json(part: &impl Serialize) -> Value {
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
    let itself = implementation.map(|block| ("Self".to_owned(), to_json(&block.for_)));
    itself.into_iter().collect()
}

/// Puts types and constants in the place of the parameters that stand for them.
pub fn with_meanings(json: Value, meanings: &HashMap<String, Value>) -> Value {
    let name = json["generic"].as_str();
    let name = name.or_else(|| json["const"]["expr"].as_str());
    if let Some(meaning) = name.and_then(|name| meanings.get(name)) {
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
    let arguments = &path["args"]["angle_bracketed"]["args"];
    let meanings = meanings_in_alias(crates, place.krate, alias, arguments);
    let type_ = without_aliases(crates, place.krate, to_json(&alias.type_));
    with_meanings(type_, &meanings)
}

/// What the parameters of an alias stand for: what is written, or their defaults.
fn meanings_in_alias(
    crates: &Crates,
    krate: usize,
    alias: &TypeAlias,
    arguments: &Value,
) -> HashMap<String, Value> {
    let arguments = arguments.as_array().into_iter().flatten();
    let mut arguments = arguments.filter_map(|argument| match argument.get("type") {
        Some(type_) => Some(type_.clone()),
        None => argument.get("const").map(|_| argument.clone()),
    });
    let mut meanings = HashMap::new();
    for parameter in &alias.generics.params {
        let default = match &parameter.kind {
            GenericParamDefKind::Lifetime { .. } => continue,
            GenericParamDefKind::Type { default, .. } => to_json(default),
            GenericParamDefKind::Const { default, .. } => json!({ "const": { "expr": default } }),
        };
        let meaning = arguments.next().unwrap_or_else(|| {
            // It can name a parameter before it.
            with_meanings(without_aliases(crates, krate, default), &meanings)
        });
        meanings.insert(parameter.name.clone(), meaning);
    }
    meanings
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
