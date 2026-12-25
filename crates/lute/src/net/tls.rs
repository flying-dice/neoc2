//! Encryption, with the certificates that the system trusts.

use std::sync::Arc;

use pkcs8::EncryptedPrivateKeyInfoRef;
use rustls::{
    ClientConfig, RootCertStore, ServerConfig,
    crypto::{CryptoProvider, aws_lc_rs},
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, pem::PemObject},
    server::WebPkiClientVerifier,
};
use rustls_platform_verifier::BuilderVerifierExt;

use super::failed;
use crate::{error::Error, fs::path_of};

pub fn provider() -> Arc<CryptoProvider> {
    aws_lc_rs::default_provider().into()
}

pub fn for_client() -> Result<ClientConfig, Error> {
    let action = "preparing encryption";
    let config = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .and_then(|config| config.with_platform_verifier());
    Ok(config.map_err(failed(action))?.with_no_client_auth())
}

/// The files that a server encrypts with, all of them as PEM.
pub struct Files<'a> {
    /// Its certificate, and then those that vouch for it.
    pub certificate: &'a [u8],
    pub key: &'a [u8],
    pub passphrase: Option<&'a [u8]>,
    /// With one, a client that shows a certificate must have one that this vouches for.
    pub authority: Option<&'a [u8]>,
}

impl Files<'_> {
    pub fn config(&self) -> Result<ServerConfig, Error> {
        let action = "preparing encryption";
        let config = ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .map_err(failed(action))?;
        let config = match self.authority {
            Some(authority) => {
                let mut roots = RootCertStore::empty();
                for certificate in certificates(authority)? {
                    roots.add(certificate).map_err(failed(action))?;
                }
                let verifier =
                    WebPkiClientVerifier::builder_with_provider(roots.into(), provider())
                        .allow_unauthenticated()
                        .build();
                config.with_client_cert_verifier(verifier.map_err(failed(action))?)
            }
            None => config.with_no_client_auth(),
        };
        config
            .with_single_cert(certificates(self.certificate)?, self.private_key()?)
            .map_err(failed(action))
    }

    fn private_key(&self) -> Result<PrivateKeyDer<'static>, Error> {
        let action = "reading the private key";
        let text = read(self.key)?;
        let Some(passphrase) = self.passphrase else {
            return PrivateKeyDer::from_pem_slice(&text).map_err(failed(action));
        };
        let text = String::from_utf8(text).map_err(failed(action))?;
        let (_, encrypted) = pkcs8::SecretDocument::from_pem(&text).map_err(failed(action))?;
        let encrypted = EncryptedPrivateKeyInfoRef::try_from(encrypted.as_bytes());
        let key = encrypted.and_then(|key| key.decrypt(passphrase));
        let key = key.map_err(failed(action))?;
        Ok(PrivatePkcs8KeyDer::from(key.as_bytes().to_vec()).into())
    }
}

fn read(path: &[u8]) -> Result<Vec<u8>, Error> {
    let path = path_of(path)?;
    std::fs::read(path).map_err(|error| Error::Path {
        action: "Error opening file",
        path: path.to_owned(),
        error,
    })
}

fn certificates(path: &[u8]) -> Result<Vec<CertificateDer<'static>>, Error> {
    let text = read(path)?;
    let certificates: Result<Vec<_>, _> = CertificateDer::pem_slice_iter(&text).collect();
    certificates.map_err(failed("reading a certificate"))
}
