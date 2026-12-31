//! The installer as a program of its own, for hosts that do not have it built in. They start it with
//! [`installer::run`], which says what they have.

use std::{env, ffi::OsString, iter::Peekable, process::ExitCode};

use neoc_module::needs;
use neoc_packages::installer;

fn main() -> ExitCode {
    let mut arguments = env::args_os().skip(1).peekable();
    let host = match parse_host(&mut arguments) {
        Ok(host) => host,
        Err(option) => return neoc_install::wrong_usage(&format!("{option} needs the names")),
    };
    let offered = match &host.native_capabilities {
        Some(names) => names.split(',').filter(|name| !name.is_empty()).collect(),
        None => needs::all(),
    };
    neoc_install::run(arguments, &host.reserved_aliases, &offered)
}

/// What the program that runs this one says that it has.
struct Host {
    reserved_aliases: String,
    /// For native modules. `None` if it does not say.
    native_capabilities: Option<String>,
}

/// Those of `neoc`, unless a host says others with the first arguments. Fails with the option that has no value.
fn parse_host(
    arguments: &mut Peekable<impl Iterator<Item = OsString>>,
) -> Result<Host, &'static str> {
    let mut value_of = |option: &'static str| {
        if arguments.next_if(|next| next == option).is_none() {
            return Ok(None);
        }
        let value = arguments.next().and_then(|value| value.into_string().ok());
        value.map(Some).ok_or(option)
    };
    let Some(reserved_aliases) = value_of(installer::RESERVED_ALIASES)? else {
        return Ok(Host {
            reserved_aliases: installer::NEOC_ALIASES.to_owned(),
            native_capabilities: None,
        });
    };
    Ok(Host {
        reserved_aliases,
        native_capabilities: value_of(installer::NATIVE_CAPABILITIES)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_says_what_it_has_only_in_its_place() {
        let host = |arguments: &[&str]| {
            let mut arguments = arguments.iter().map(OsString::from).peekable();
            let host = parse_host(&mut arguments);
            let host = host.map(|host| (host.reserved_aliases, host.native_capabilities));
            (host, arguments.count())
        };
        let (reserved, native) = (installer::RESERVED_ALIASES, installer::NATIVE_CAPABILITIES);
        let both = Ok(("a".to_owned(), Some(String::new())));
        assert_eq!(host(&[reserved, "a", native, "", "--locked"]), (both, 1));
        let neoc = Ok((installer::NEOC_ALIASES.to_owned(), None));
        assert_eq!(host(&[native, "objects"]), (neoc, 2));
        assert_eq!(host(&[reserved, "a", native]), (Err(native), 0));
        assert_eq!(host(&[reserved]), (Err(reserved), 0));
    }
}
