//! What a server needs for TLS.

use std::fs;

use openssl::{
    pkey::PKey,
    ssl::{SslContext, SslMethod, SslMode, SslVerifyMode, SslVersion},
    stack::Stack,
    x509::X509,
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
    // What could not be written yet is at another address if more comes behind it.
    context.set_mode(SslMode::ACCEPT_MOVING_WRITE_BUFFER);
    // OpenSSL's crate takes only names in UTF-8, so the files are read here.
    let mut chain = X509::stack_from_pem(&read(certificate)?).ok()?.into_iter();
    context.set_certificate(&*chain.next()?).ok()?;
    for certificate in chain {
        context.add_extra_chain_cert(certificate).ok()?;
    }
    let key = read(key)?;
    // With an empty one, OpenSSL does not ask for it at the terminal.
    let key = PKey::private_key_from_pem_passphrase(&key, passphrase).ok()?;
    context.set_private_key(&key).ok()?;
    context.check_private_key().ok()?;
    if !authorities.is_empty() {
        let authorities = X509::stack_from_pem(&read(authorities)?).ok()?;
        if authorities.is_empty() {
            return None;
        }
        let mut names = Stack::new().ok()?;
        for authority in authorities {
            names.push(authority.subject_name().to_owned().ok()?).ok()?;
            context.cert_store_mut().add_cert(authority).ok()?;
        }
        context.set_client_ca_list(names);
        context.set_verify(SslVerifyMode::PEER);
    }
    Some(context.build())
}

fn read(path: &[u8]) -> Option<Vec<u8>> {
    fs::read(os_text::from_bytes(path)?).ok()
}
