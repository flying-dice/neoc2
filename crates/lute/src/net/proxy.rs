//! Which proxy the environment variables name. libcurl reads those of the process, but what scripts have set is
//! [kept elsewhere](crate::environment).

use curl::easy::Easy2;

use super::address::Address;
use crate::environment;

/// For a request that libcurl can carry on to other addresses. If a script has changed nothing, libcurl looks for itself, each time anew.
/// Otherwise all of them use the proxy of the first address.
pub fn follow_changes<H>(easy: &mut Easy2<H>, url: &[u8]) -> Result<(), curl::Error> {
    let is_of_proxy = |name: &[u8]| name.to_ascii_lowercase().ends_with(b"_proxy");
    if environment::has_changed(is_of_proxy) {
        set(easy, scheme_of(url))?;
    }
    Ok(())
}

/// Names the proxy for addresses of this scheme, or that there is none.
pub fn set<H>(easy: &mut Easy2<H>, scheme: &str) -> Result<(), curl::Error> {
    // The first ones are as in the libcurl of Lute, which has its own names of schemes in capitals for WebSockets. A server that runs programs for
    // its clients sets `HTTP_PROXY` to what a client sends, so nobody reads that one.
    let of_scheme: &[&str] = match scheme {
        "https" => &["https_proxy", "HTTPS_PROXY"],
        "ftp" => &["ftp_proxy", "FTP_PROXY"],
        "ftps" => &["ftps_proxy", "FTPS_PROXY"],
        "ws" => &["WS_proxy", "WS_PROXY", "http_proxy"],
        "wss" => &["WSS_proxy", "WSS_PROXY", "https_proxy", "HTTPS_PROXY"],
        _ => &["http_proxy"],
    };
    let mut names = of_scheme.iter().chain(&["all_proxy", "ALL_PROXY"]);
    let proxy = names.find_map(|name| variable(name));
    let exceptions = ["no_proxy", "NO_PROXY"].into_iter().find_map(variable);
    easy.proxy(&proxy.unwrap_or_default())?;
    easy.noproxy(&exceptions.unwrap_or_default())
}

fn scheme_of(url: &[u8]) -> &'static str {
    let address = Address::new(url);
    let is_ftp_by_name = url.to_ascii_lowercase().starts_with(b"ftp.");
    let mut schemes = ["https", "ftp", "ftps"].into_iter();
    let scheme = schemes.find(|scheme| address.has_scheme(scheme));
    scheme.unwrap_or(if is_ftp_by_name { "ftp" } else { "http" })
}

/// An empty one is none.
fn variable(name: &str) -> Option<String> {
    let value = environment::get(name.as_bytes()).ok()??;
    (!value.is_empty()).then(|| String::from_utf8_lossy(&value).into_owned())
}
