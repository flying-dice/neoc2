//! What `@lute/crypto` of an app calls: hashes and secret boxes, in the formats of Lute, which has them from BoringSSL and libsodium. They reach nothing but random bytes.

use std::io::ErrorKind;

use blake2::{Blake2b, digest::consts::U32};
use crypto_secretbox::{Key, KeyInit, Nonce, Tag, XSalsa20Poly1305, aead::AeadInPlace};
use luau_vm::{Coded, Module, Offer, TextError};
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

use crate::library::module;

pub const MODULE: Module = module(c"crypto", || {
    vec![
        Offer::new(c"digest", digest),
        Offer::new(c"new_key", random::<KEY_SIZE>),
        Offer::new(c"new_nonce", random::<NONCE_SIZE>),
        Offer::new(c"seal", seal),
        Offer::new(c"open", open),
        Offer::new(c"hash_password", refuse_passwords),
        Offer::new(c"is_password", refuse_passwords),
    ]
});

const KEY_SIZE: usize = XSalsa20Poly1305::KEY_SIZE;
const NONCE_SIZE: usize = XSalsa20Poly1305::NONCE_SIZE;
/// A sealed message starts with a tag that proves it unchanged.
const TAG_SIZE: usize = XSalsa20Poly1305::TAG_SIZE;

/// Each call would need 1 GiB, which the limit of a VM does not count, and hold up its VM for seconds.
fn refuse_passwords() -> Result<(), TextError> {
    let problem = "NeoCloud does not offer the password functions of `@lute/crypto` to apps";
    Err(TextError(problem.to_owned()))
}

/// The hash of a message, by the function `md5`, `sha1`, `sha256`, `sha512` or `blake2b256`.
fn digest(function: &str, message: &[u8]) -> Result<Vec<u8>, Coded> {
    Ok(match function {
        "md5" => Md5::digest(message).to_vec(),
        "sha1" => Sha1::digest(message).to_vec(),
        "sha256" => Sha256::digest(message).to_vec(),
        "sha512" => Sha512::digest(message).to_vec(),
        "blake2b256" => Blake2b::<U32>::digest(message).to_vec(),
        _ => {
            let problem = format!("unknown hash function: {function}");
            return Err(refusal(ErrorKind::InvalidInput, problem));
        }
    })
}

/// Encrypts a message, so that [`open`] also notices any change to it. [`open`] needs the same nonce and key.
fn seal(message: &[u8], nonce: &[u8], key: &[u8]) -> Result<Vec<u8>, Coded> {
    let (nonce, cipher) = (read_nonce(nonce)?, cipher(key)?);
    let mut sealed = copied(&[&[0; TAG_SIZE], message])?;
    let (place_of_tag, message) = sealed.split_at_mut(TAG_SIZE);
    let tag = cipher.encrypt_in_place_detached(&nonce, b"", message);
    // It only fails for a message that is longer than any memory.
    let tag = tag.map_err(|_| refusal(ErrorKind::Other, "the message is too long"))?;
    place_of_tag.copy_from_slice(&tag);
    Ok(sealed)
}

/// The message that [`seal`] got, if the sealed bytes, the nonce and the key are those of it.
fn open(sealed: &[u8], nonce: &[u8], key: &[u8]) -> Result<Vec<u8>, Coded> {
    let cannot_open = || refusal(ErrorKind::InvalidData, "open: failed to verify the message");
    let (nonce, cipher) = (read_nonce(nonce)?, cipher(key)?);
    let (tag, message) = sealed
        .split_first_chunk::<TAG_SIZE>()
        .ok_or_else(cannot_open)?;
    let mut message = copied(&[message])?;
    cipher
        .decrypt_in_place_detached(&nonce, b"", &mut message, &Tag::from(*tag))
        .map_err(|_| cannot_open())?;
    Ok(message)
}

/// These bytes, one behind the other. A script can pass so many that there is no memory for another copy.
fn copied(parts: &[&[u8]]) -> Result<Vec<u8>, Coded> {
    let mut all = Vec::new();
    for part in parts {
        all.try_reserve_exact(part.len())
            .map_err(|_| refusal(ErrorKind::OutOfMemory, "not enough memory"))?;
        all.extend_from_slice(part);
    }
    Ok(all)
}

fn read_nonce(nonce: &[u8]) -> Result<Nonce, Coded> {
    sized::<NONCE_SIZE>("nonce", nonce).map(Nonce::from)
}

fn cipher(key: &[u8]) -> Result<XSalsa20Poly1305, Coded> {
    let key = sized::<KEY_SIZE>("key", key)?;
    Ok(XSalsa20Poly1305::new(&Key::from(key)))
}

fn sized<const SIZE: usize>(what: &str, bytes: &[u8]) -> Result<[u8; SIZE], Coded> {
    let problem = |_| format!("the {what} does not have {SIZE} bytes");
    bytes
        .try_into()
        .map_err(problem)
        .map_err(|problem| refusal(ErrorKind::InvalidInput, problem))
}

/// For a key, or for a nonce: that is no secret, but no two messages with the same key may have the same one.
fn random<const SIZE: usize>() -> Result<Vec<u8>, Coded> {
    let mut bytes = vec![0; SIZE];
    getrandom::fill(&mut bytes).map_err(|error| {
        let problem = format!("the system has no random bytes: {error}");
        refusal(ErrorKind::Other, problem)
    })?;
    Ok(bytes)
}

fn refusal(kind: ErrorKind, problem: impl Into<String>) -> Coded {
    Coded::of_kind(problem.into(), &kind, "error")
}

#[cfg(test)]
mod tests {
    use luau_vm::ErrorCode;

    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// The hashes are from Python's `hashlib`.
    #[test]
    fn a_digest_is_that_of_the_named_function() {
        for (name, expected) in [
            ("md5", "209b673e64b9d7ce0bb19d272d2b1fe6"),
            ("sha1", "7068df413e1f46f31e0596ffde80a0fa79ece7d1"),
            (
                "sha256",
                "ed086a3a203062f8a0aab95598b961c62dd637bfb15df906830060e1c604bae5",
            ),
            (
                "sha512",
                "1cb32aa720c3e6ae1050a6496fe71aa2b0873733e1843f9f421edb773d110938a068f8b81bc6010f3d9f807f7f477a8d42ce70f83c48c654912c7bb475996fac",
            ),
            (
                "blake2b256",
                "c4c92479256b043e6511909db6cd719576f04a16ea5605b281e5df2e9d078d2c",
            ),
        ] {
            assert_eq!(hex(&digest(name, b"pears").unwrap()), expected, "{name}");
        }
        assert_eq!(code(digest("SHA256", b"pears")), "invalid_input");
    }

    fn code(result: Result<Vec<u8>, Coded>) -> String {
        result.err().unwrap().code().to_owned()
    }

    /// Made with libsodium.
    #[test]
    fn boxes_are_those_of_libsodium() {
        let key: Vec<u8> = (0..32).collect();
        let nonce: Vec<u8> = (0..24).collect();
        let sealed =
            b"\xb6\xa5\xc9\x53\x94\xa2\xe8\xd5\x08\x59\xda\xa9\x47\xdd\xb5\x37\x2e\x9a\x59\x3d\xb4";
        assert_eq!(open(sealed, &nonce, &key).unwrap(), b"pears");
        assert_eq!(seal(b"pears", &nonce, &key).unwrap(), sealed);
    }

    #[test]
    fn a_box_only_opens_as_it_was_sealed() {
        let key = random::<KEY_SIZE>().unwrap();
        let nonce = random::<NONCE_SIZE>().unwrap();
        let other_nonce = random::<NONCE_SIZE>().unwrap();
        assert_ne!(nonce, other_nonce);
        let sealed = seal(b"pears", &nonce, &key).unwrap();
        assert_eq!(open(&sealed, &nonce, &key).unwrap(), b"pears");
        assert_ne!(seal(b"pears", &other_nonce, &key).unwrap(), sealed);

        let mut changed = sealed.clone();
        changed[17] ^= 1;
        let other_key = random::<KEY_SIZE>().unwrap();
        for (sealed, nonce, key) in [
            (&changed[..], &nonce, &key),
            (&sealed[..], &other_nonce, &key),
            (&sealed[..], &nonce, &other_key),
            (&b""[..], &nonce, &key),
        ] {
            assert_eq!(code(open(sealed, nonce, key)), "invalid_data");
        }
        for (nonce, key) in [(&nonce[1..], &key[..]), (&nonce[..], &key[1..])] {
            assert_eq!(code(open(&sealed, nonce, key)), "invalid_input");
            assert_eq!(code(seal(b"pears", nonce, key)), "invalid_input");
        }
    }
}
