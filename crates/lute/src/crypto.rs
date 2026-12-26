//! Hashes, secret boxes and passwords, in the formats of Lute, which has them from BoringSSL and libsodium.

use argon2::{Algorithm, Argon2, MIN_SALT_LEN, Params, Version};
use base64ct::{Base64Unpadded, Encoding};
use blake2::{Blake2b, digest::consts::U32};
use crypto_secretbox::{Key, KeyInit, Nonce, Tag, XSalsa20Poly1305, aead::AeadInPlace};
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use subtle::ConstantTimeEq;

use crate::error::{Error, shown};

const KEY_SIZE: usize = XSalsa20Poly1305::KEY_SIZE;
const NONCE_SIZE: usize = XSalsa20Poly1305::NONCE_SIZE;
/// A sealed message starts with a tag that proves it unchanged.
const TAG_SIZE: usize = XSalsa20Poly1305::TAG_SIZE;
/// What a password hash costs. `crypto_pwhash_MEMLIMIT_SENSITIVE`, in KiB.
const PASSWORD_MEMORY_KIB: u32 = 1 << 20;
/// `crypto_pwhash_OPSLIMIT_SENSITIVE`.
const PASSWORD_ROUNDS: u32 = 4;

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

/// Random bytes for [`seal`]. They are no secret, but no two messages with the same key may have the same ones.
pub fn new_nonce() -> Result<Vec<u8>, Error> {
    random::<NONCE_SIZE>().map(Vec::from)
}

/// Encrypts a message, so that [`open`] also notices any change to it. [`open`] needs the same nonce and key.
pub fn seal(message: &[u8], nonce: &[u8], key: &[u8]) -> Result<Vec<u8>, Error> {
    let (nonce, cipher) = (read_nonce(nonce)?, cipher(key)?);
    let mut sealed = copied(&[&[0; TAG_SIZE], message])?;
    let (place_of_tag, message) = sealed.split_at_mut(TAG_SIZE);
    let tag = cipher.encrypt_in_place_detached(&nonce, b"", message);
    // It only fails for a message that is longer than any memory.
    place_of_tag.copy_from_slice(&tag.map_err(|_| Error::CannotSealBox)?);
    Ok(sealed)
}

/// The message that [`seal`] got. [`Error::CannotOpenBox`] if the sealed bytes, the nonce or the key are not
/// those of it, and [`Error::WrongLength`] if a nonce or a key cannot have this length.
pub fn open(sealed: &[u8], nonce: &[u8], key: &[u8]) -> Result<Vec<u8>, Error> {
    let (nonce, cipher) = (read_nonce(nonce)?, cipher(key)?);
    let (tag, message) = sealed
        .split_first_chunk::<TAG_SIZE>()
        .ok_or(Error::CannotOpenBox)?;
    let mut message = copied(&[message])?;
    cipher
        .decrypt_in_place_detached(&nonce, b"", &mut message, &Tag::from(*tag))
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

    let salt = random::<16>()?;
    let mut hash = [0; 32];
    Params::new(memory_kib, rounds, 1, Some(hash.len()))
        .and_then(|costs| {
            argon2(Algorithm::Argon2id, costs).hash_password_into(password, &salt, &mut hash)
        })
        .map_err(|_| Error::CannotHashPassword)?;
    let mut text = format!(
        "$argon2id$v=19$m={memory_kib},t={rounds},p=1${}${}",
        Base64Unpadded::encode_string(&salt),
        Base64Unpadded::encode_string(&hash)
    )
    .into_bytes();
    text.resize(SIZE, 0);
    Ok(text)
}

/// Whether the hash is one of this password. As in Lute it is `false` for a text that is no hash, and if the system does not have the
/// memory.
///
/// How much memory and time it takes is in the hash.
pub fn is_password(hash: &[u8], password: &[u8]) -> bool {
    let text = hash.split(|&byte| byte == 0).next().unwrap_or_default();
    let Some((argon2, salt, expected)) = str::from_utf8(text).ok().and_then(read_hash) else {
        return false;
    };
    let Some(mut calculated) = zeros(expected.len()) else {
        return false;
    };
    let hashed = argon2.hash_password_into(password, &salt, &mut calculated);
    hashed.is_ok() && calculated.ct_eq(&expected).into()
}

/// The function with its costs, the salt and the hash in a text that libsodium takes. That is the form in which it writes one, but with any costs, and
/// with a salt and a hash of other lengths too. `None` for anything else, and if there is no memory.
fn read_hash(text: &str) -> Option<(Argon2<'static>, Vec<u8>, Vec<u8>)> {
    /// `ARGON2_MIN_OUTLEN`.
    const MIN_SIZE: usize = 16;

    // One more than there can be, because a script can pass a text of as many as it likes.
    let parts: Vec<_> = text.splitn(7, '$').collect();
    let &["", algorithm, "v=19", costs, salt, hash] = &parts[..] else {
        return None;
    };
    let algorithm = match algorithm {
        "argon2i" => Algorithm::Argon2i,
        "argon2id" => Algorithm::Argon2id,
        _ => return None,
    };
    let salt = from_base64(salt)?;
    let hash = from_base64(hash)?;
    // `argon2` would only look at the salt after it has the memory that the text asks for.
    if hash.len() < MIN_SIZE || salt.len() < MIN_SALT_LEN {
        return None;
    }
    let numbers: Vec<_> = (costs.split(','))
        .zip(["m=", "t=", "p="])
        .map(|(cost, name)| cost.strip_prefix(name)?.parse().ok())
        .collect::<Option<_>>()?;
    let &[memory_kib, rounds, lanes] = &numbers[..] else {
        return None;
    };
    // There is one way to write each number, so without a sign or a 0 in front, and nothing after them.
    if costs != format!("m={memory_kib},t={rounds},p={lanes}") {
        return None;
    }
    let costs = Params::new(memory_kib, rounds, lanes, Some(hash.len())).ok()?;
    Some((argon2(algorithm, costs), salt, hash))
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut bytes = zeros(text.len())?;
    let size = Base64Unpadded::decode(text, &mut bytes).ok()?.len();
    bytes.truncate(size);
    Some(bytes)
}

/// `None` if there is no memory for so many.
fn zeros(count: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(count).ok()?;
    bytes.resize(count, 0);
    Some(bytes)
}

fn argon2(algorithm: Algorithm, costs: Params) -> Argon2<'static> {
    Argon2::new(algorithm, Version::V0x13, costs)
}

fn read_nonce(nonce: &[u8]) -> Result<Nonce, Error> {
    let nonce: [u8; NONCE_SIZE] = nonce.try_into().map_err(|_| Error::WrongLength {
        what: "nonce",
        expected: NONCE_SIZE,
    })?;
    Ok(Nonce::from(nonce))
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
