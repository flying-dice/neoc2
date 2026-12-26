//! Hashes, secret boxes and passwords, in the formats of Lute, which has them from BoringSSL and libsodium.

use argon2::{
    Algorithm, Argon2, Params, PasswordHasher, PasswordVerifier, Version,
    password_hash::{Error as HashingError, phc::PasswordHash},
};
use blake2::{Blake2b, digest::consts::U32};
use crypto_secretbox::{Key, KeyInit, Nonce, Tag, XSalsa20Poly1305, aead::AeadInPlace};
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

use crate::error::{Error, shown};

const KEY_SIZE: usize = XSalsa20Poly1305::KEY_SIZE;
const NONCE_SIZE: usize = XSalsa20Poly1305::NONCE_SIZE;
/// A sealed message starts with a tag that proves it unchanged.
const TAG_SIZE: usize = XSalsa20Poly1305::TAG_SIZE;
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
    let cipher = cipher(key)?;
    let nonce = random::<NONCE_SIZE>()?;
    let mut sealed = copied(&[&[0; TAG_SIZE], message])?;
    let (place_of_tag, message) = sealed.split_at_mut(TAG_SIZE);
    let tag = cipher.encrypt_in_place_detached(&Nonce::from(nonce), b"", message);
    // It only fails for a message that is longer than any memory.
    place_of_tag.copy_from_slice(&tag.map_err(|_| Error::CannotSealBox)?);
    Ok((sealed, nonce.into()))
}

/// The message that [`seal`] got. [`Error::CannotOpenBox`] if the sealed bytes, the nonce or the key are not
/// those of it, and [`Error::WrongLength`] if a nonce or a key cannot have this length.
pub fn open(sealed: &[u8], nonce: &[u8], key: &[u8]) -> Result<Vec<u8>, Error> {
    let nonce: [u8; NONCE_SIZE] = nonce.try_into().map_err(|_| Error::WrongLength {
        what: "nonce",
        expected: NONCE_SIZE,
    })?;
    let cipher = cipher(key)?;
    let (tag, message) = sealed
        .split_first_chunk::<TAG_SIZE>()
        .ok_or(Error::CannotOpenBox)?;
    let mut message = copied(&[message])?;
    cipher
        .decrypt_in_place_detached(&Nonce::from(nonce), b"", &mut message, &Tag::from(*tag))
        .map_err(|_| Error::CannotOpenBox)?;
    Ok(message)
}

/// These bytes, one behind the other. A script can pass so many that there is no memory for another copy.
fn copied(parts: &[&[u8]]) -> Result<Vec<u8>, Error> {
    let mut all = Vec::new();
    for part in parts {
        all.try_reserve_exact(part.len())
            .map_err(|_| Error::NotEnoughMemory)?;
        all.extend_from_slice(part);
    }
    Ok(all)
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
        .map_err(|error| match error {
            HashingError::OutOfMemory => Error::NotEnoughMemory,
            _ => Error::PasswordHash(error),
        })?;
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
    // The same as in libsodium, which only reads what it writes itself. `Params::try_from` does not check this: it takes the costs in any
    // order, and has values of its own for those that are missing.
    let is_known = matches!(
        Algorithm::try_from(hash.algorithm.as_str()),
        Ok(Algorithm::Argon2i | Algorithm::Argon2id)
    ) && hash.version == Some(Version::V0x13.into());
    let names_of_costs = hash.params.iter().map(|(name, _)| name.to_string());
    if !is_known
        || !names_of_costs.eq(["m", "t", "p"])
        || hash.salt.is_none()
        || hash.hash.is_none()
    {
        return Ok(false);
    }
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
        Err(HashingError::OutOfMemory) => Err(Error::NotEnoughMemory),
        Err(_) => Ok(false),
    }
}

fn cipher(key: &[u8]) -> Result<XSalsa20Poly1305, Error> {
    let key: [u8; KEY_SIZE] = key.try_into().map_err(|_| Error::WrongLength {
        what: "key",
        expected: KEY_SIZE,
    })?;
    Ok(XSalsa20Poly1305::new(&Key::from(key)))
}

fn random<const SIZE: usize>() -> Result<[u8; SIZE], Error> {
    let mut bytes = [0; SIZE];
    getrandom::fill(&mut bytes).map_err(Error::Random)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests;
