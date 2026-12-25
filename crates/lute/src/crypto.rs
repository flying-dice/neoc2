//! Hashes, secret boxes and passwords, in the formats of Lute, which has them from BoringSSL and libsodium.

use argon2::{
    Algorithm, Argon2, Params, PasswordHasher, PasswordVerifier, Version,
    password_hash::{Error as HashingError, phc::PasswordHash},
};
use blake2::{Blake2b, digest::consts::U32};
use crypto_secretbox::{Key, KeyInit, Nonce, XSalsa20Poly1305, aead::Aead};
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

use crate::error::{Error, shown};

const KEY_SIZE: usize = XSalsa20Poly1305::KEY_SIZE;
const NONCE_SIZE: usize = XSalsa20Poly1305::NONCE_SIZE;
/// What a password hash costs. `crypto_pwhash_MEMLIMIT_SENSITIVE`, in KiB.
pub(crate) const PASSWORD_MEMORY_KIB: u32 = 1 << 20;
/// `crypto_pwhash_OPSLIMIT_SENSITIVE`.
pub(crate) const PASSWORD_ROUNDS: u32 = 4;

/// The hash of a message, by the function `md5`, `sha1`, `sha256`, `sha512` or `blake2b256`.
pub fn digest(function: &str, message: &[u8]) -> Result<Vec<u8>, Error> {
    Ok(match function {
        "md5" => Md5::digest(message).to_vec(),
        "sha1" => Sha1::digest(message).to_vec(),
        "sha256" => Sha256::digest(message).to_vec(),
        "sha512" => Sha512::digest(message).to_vec(),
        "blake2b256" => Blake2b::<U32>::digest(message).to_vec(),
        _ => return Err(Error::UnknownHash(shown(function.as_bytes()))),
    })
}

/// A new key for [`seal`].
pub fn new_key() -> Result<Vec<u8>, Error> {
    random::<KEY_SIZE>().map(Vec::from)
}

/// Encrypts a message, so that [`open`] also notices any change to it. Gives what it has become, and the nonce, which
/// is random and no secret.
pub fn seal(message: &[u8], key: &[u8]) -> Result<(Vec<u8>, Vec<u8>), Error> {
    let nonce = random::<NONCE_SIZE>()?;
    let sealed = cipher(key)?.encrypt(&Nonce::from(nonce), message);
    // It only fails for a message that is longer than any memory.
    let sealed = sealed.map_err(|_| Error::CannotSeal)?;
    Ok((sealed, nonce.into()))
}

/// The message that [`seal`] got. [`Error::CannotOpen`] if the sealed bytes, the nonce or the key are not
/// those of it, and [`Error::WrongLength`] if a nonce or a key cannot have this length.
pub fn open(sealed: &[u8], nonce: &[u8], key: &[u8]) -> Result<Vec<u8>, Error> {
    let nonce: [u8; NONCE_SIZE] = nonce
        .try_into()
        .map_err(|_| Error::WrongLength("nonce", NONCE_SIZE))?;
    let opened = cipher(key)?.decrypt(&Nonce::from(nonce), sealed);
    opened.map_err(|_| Error::CannotOpen)
}

/// What to keep of a password, so that [`is_password`] knows it again: a text for all of libsodium's functions, with
/// zeros up to 128 bytes. It takes seconds and 1 GiB of memory, to make guessing expensive.
pub fn hash_password(password: &[u8]) -> Result<Vec<u8>, Error> {
    hash_with(password, PASSWORD_MEMORY_KIB, PASSWORD_ROUNDS)
}

fn hash_with(password: &[u8], memory_kib: u32, rounds: u32) -> Result<Vec<u8>, Error> {
    /// `crypto_pwhash_STRBYTES`.
    const SIZE: usize = 128;

    let parameters = Params::new(memory_kib, rounds, 1, None);
    let parameters = parameters.map_err(|error| Error::PasswordHash(error.into()))?;
    let hasher = Argon2::new(Algorithm::Argon2id, Version::V0x13, parameters);
    let hash = hasher
        .hash_password(password)
        .map_err(Error::PasswordHash)?;
    let mut hash = hash.to_string().into_bytes();
    hash.resize(SIZE, 0);
    Ok(hash)
}

/// Whether the hash is one of this password. `false` also for a text that is no hash.
///
/// How much memory and time it takes is in the hash. An error if that is more than for one of [`hash_password`], because
/// a hash can come from a stranger, or if the system does not have the memory.
pub fn is_password(hash: &[u8], password: &[u8]) -> Result<bool, Error> {
    let text = hash.split(|&byte| byte == 0).next().unwrap_or_default();
    let Ok(text) = str::from_utf8(text) else {
        return Ok(false);
    };
    let Ok(hash) = PasswordHash::new(text) else {
        return Ok(false);
    };
    let Ok(costs) = Params::try_from(&hash) else {
        return Ok(false);
    };
    let work = |memory_kib: u32, rounds: u32| u64::from(memory_kib) * u64::from(rounds);
    if costs.m_cost() > PASSWORD_MEMORY_KIB
        || work(costs.m_cost(), costs.t_cost()) > work(PASSWORD_MEMORY_KIB, PASSWORD_ROUNDS)
    {
        return Err(Error::ExpensivePasswordHash);
    }
    match Argon2::default().verify_password(password, &hash) {
        Ok(()) => Ok(true),
        Err(error @ HashingError::OutOfMemory) => Err(Error::PasswordHash(error)),
        Err(_) => Ok(false),
    }
}

fn cipher(key: &[u8]) -> Result<XSalsa20Poly1305, Error> {
    let key: [u8; KEY_SIZE] = key
        .try_into()
        .map_err(|_| Error::WrongLength("key", KEY_SIZE))?;
    Ok(XSalsa20Poly1305::new(&Key::from(key)))
}

fn random<const SIZE: usize>() -> Result<[u8; SIZE], Error> {
    let mut bytes = [0; SIZE];
    getrandom::fill(&mut bytes).map_err(Error::Random)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests;
