use jsonc_parser::{
    ParseOptions,
    cst::{CstNode, CstRootNode},
};

use crate::{Error, archive::Files, luau_data::check_parsable, release::Release};

const FILE: &str = "neoc.json";

/// Nobody reads more in one line, and a package can list a million.
const MOST_SHOWN: usize = 20;

const LONGEST_NAME: usize = 100;

/// A line with the modules that the author of a package asks its users to allow, if there are any. It is no error if they cannot
/// be told: whoever installs a package cannot repair it, and neoc refuses these modules in any case.
pub fn line_for_requested_modules(release: &Release, files: &Files) -> Option<String> {
    let modules = match requested_modules(files) {
        Ok(modules) if modules.is_empty() => return None,
        Ok(modules) => modules,
        Err(reason) => {
            return Some(format!(
                "warning: neoc cannot tell what `{release}` asks you to allow: {reason}"
            ));
        }
    };
    let shown = &modules[..modules.len().min(MOST_SHOWN)];
    let more = match modules.len() - shown.len() {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    Some(format!(
        "{release} asks you to allow {}{more}. Installing it has allowed nothing",
        shown.join(", ")
    ))
}

fn requested_modules(files: &Files) -> Result<Vec<String>, Error> {
    let Some(text) = files.text(FILE)? else {
        return Ok(Vec::new());
    };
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
