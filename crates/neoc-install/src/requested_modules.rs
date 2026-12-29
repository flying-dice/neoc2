use neoc_packages::allow_list::{self, FILE};

use crate::{Error, archive::Files, shown::list_of, source::Source};

/// A line with the modules that the author of a package asks its users to allow, if there are any. It is no error if they cannot
/// be told: whoever installs a package cannot repair it, and neoc refuses these modules in any case.
pub fn line_for_requested_modules(source: &Source, files: &Files) -> Option<String> {
    let modules = match requested_modules(files) {
        Ok(modules) if modules.is_empty() => return None,
        Ok(modules) => modules,
        Err(reason) => {
            return Some(format!(
                "warning: neoc cannot tell what `{source}` asks you to allow: {reason}"
            ));
        }
    };
    Some(format!(
        "{source} asks you to allow {}. Installing it has allowed nothing",
        list_of(&modules)
    ))
}

fn requested_modules(files: &Files) -> Result<Vec<String>, Error> {
    files
        .text(FILE)?
        .map_or_else(|| Ok(Vec::new()), allow_list::parse)
}
