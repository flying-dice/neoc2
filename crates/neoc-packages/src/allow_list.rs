//! What a `neoc.json` lists under `allow`. `neoc install` prints the list of a package, and `neoc` asks for the list of a
//! project.

use jsonc_parser::{
    ParseOptions,
    cst::{CstNode, CstRootNode},
};

use crate::check_parsable;

/// The file that has the list.
pub const FILE: &str = "neoc.json";
/// In bytes, without an `@` in front.
pub const LONGEST_NAME: usize = 100;

/// The names that the text of a `neoc.json` lists, as `--allow` takes them. Empty if it has no list.
pub fn parse(text: &str) -> Result<Vec<String>, String> {
    check_parsable(text).map_err(|error| format!("{FILE}: {error}"))?;
    let root = CstRootNode::parse(text, &ParseOptions::default())
        .map_err(|error| format!("its `{FILE}` is not valid JSON: {error}"))?;
    let object = root
        .object_value()
        .ok_or_else(|| format!("its `{FILE}` is not an object"))?;
    let mut lists = object
        .properties()
        .into_iter()
        .filter(|property| property.decoded_name().is_some_and(|name| name == "allow"));
    let Some(list) = lists.next() else {
        return Ok(Vec::new());
    };
    if lists.next().is_some() {
        return Err(format!("its `{FILE}` has `allow` twice"));
    }
    let modules = list.array_value().and_then(|list| {
        let modules = list.elements().into_iter().map(|module| name_in(&module));
        modules.collect::<Option<Vec<_>>>()
    });
    modules.ok_or_else(|| format!("`allow` in its `{FILE}` is not a list of modules"))
}

/// `None` for what `--allow` never takes. A text with spaces in it could look like a sentence of neoc, and `-A` would allow everything.
fn name_in(value: &CstNode) -> Option<String> {
    let name = value.as_string_lit()?.decoded_value().ok()?;
    let (rest, others) = match name.strip_prefix('@') {
        Some(rest) => (rest, "/_-."),
        None => (name.as_str(), "_-."),
    };
    let is_name = (1..=LONGEST_NAME).contains(&rest.len())
        && !rest.starts_with('-')
        && rest
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || others.contains(letter));
    is_name.then_some(name)
}
