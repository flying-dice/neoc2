//! What a server needs for TLS.

use std::{fs, path::PathBuf};

use openssl::{
    pkey::PKey,
    ssl::{SslContext, SslMethod, SslVerifyMode, SslVersion},
    x509::X509Name,
};

use crate::os_text;

/// The names of the files with the certificate and its key, the passphrase of the key, and the name of a file with the authorities whose
/// certificates clients can have. Each of the last two can be empty.
pub type Files<'a> = [&'a [u8]; 4];

/// Nothing if OpenSSL cannot use one of them. Lute has no more to say about it either.
pub fn context([certificate, key, passphrase, authorities]: Files<'_>) -> Option<SslContext> {
    let mut context = SslContext::builder(SslMethod::tls_server()).ok()?;
    context
        .set_min_proto_version(Some(SslVersion::TLS1_2))
        .ok()?;
    context
        .set_certificate_chain_file(&*path(certificate)?)
        .ok()?;
    let key = fs::read(path(key)?).ok()?;
    // With an empty one, OpenSSL does not ask for it at the terminal.
    let key = PKey::private_key_from_pem_passphrase(&key, passphrase).ok()?;
    context.set_private_key(&key).ok()?;
    context.check_private_key().ok()?;
    if !authorities.is_empty() {
        let file = path(authorities)?;
        context.set_ca_file(&*file).ok()?;
        context.set_client_ca_list(X509Name::load_client_ca_file(&*file).ok()?);
        context.set_verify(SslVerifyMode::PEER);
    }
    Some(context.build())
}

fn path(bytes: &[u8]) -> Option<PathBuf> {
    os_text::from_bytes(bytes).map(|path| path.into_owned().into())
}
