use std::io::ErrorKind;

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
    let refused = digest("SHA256", b"pears").unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::InvalidInput);
}

/// Made with libsodium.
#[test]
fn a_box_and_a_password_of_libsodium_open_here() {
    let key: Vec<u8> = (0..32).collect();
    let nonce: Vec<u8> = (0..24).collect();
    let sealed =
        b"\xb6\xa5\xc9\x53\x94\xa2\xe8\xd5\x08\x59\xda\xa9\x47\xdd\xb5\x37\x2e\x9a\x59\x3d\xb4";
    assert_eq!(open(sealed, &nonce, &key).unwrap(), b"pears");

    let hash = b"$argon2id$v=19$m=8,t=1,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM\0\0";
    assert!(is_password(hash, b"pears").unwrap());
}

#[test]
fn a_box_only_opens_as_it_was_sealed() {
    let key = new_key().unwrap();
    let (sealed, nonce) = seal(b"pears", &key).unwrap();
    assert_eq!(open(&sealed, &nonce, &key).unwrap(), b"pears");
    let (again, other_nonce) = seal(b"pears", &key).unwrap();
    assert!(sealed != again && nonce != other_nonce);

    let kind =
        |sealed: &[u8], nonce: &[u8], key: &[u8]| open(sealed, nonce, key).unwrap_err().kind();
    let mut changed = sealed.clone();
    changed[17] ^= 1;
    assert_eq!(kind(&changed, &nonce, &key), ErrorKind::InvalidData);
    assert_eq!(kind(&sealed, &other_nonce, &key), ErrorKind::InvalidData);
    assert_eq!(
        kind(&sealed, &nonce, &new_key().unwrap()),
        ErrorKind::InvalidData
    );
    assert_eq!(kind(b"", &nonce, &key), ErrorKind::InvalidData);
    assert_eq!(kind(&sealed, &nonce[1..], &key), ErrorKind::InvalidInput);
    assert_eq!(kind(&sealed, &nonce, &key[1..]), ErrorKind::InvalidInput);
}

/// With little memory, because the real amount takes minutes without optimisation.
#[test]
fn a_hash_knows_its_password() {
    let hash = hash_with(b"pears", 64, 1).unwrap();
    assert_eq!(hash.len(), 128);
    assert!(is_password(&hash, b"pears").unwrap());
    assert!(!is_password(&hash, b"plums").unwrap());
}

#[test]
fn what_libsodium_does_not_write_is_no_hash() {
    const SALT_AND_HASH: &str =
        "$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM";
    // So much is refused with an error in a hash.
    const COSTS: &str = "$m=1048577,t=1,p=1";

    let in_a_hash = |costs| format!("$argon2id$v=19${costs}{SALT_AND_HASH}");
    for no_hash in [
        "pears".to_owned(),
        format!("$argon2id$v=19{COSTS}"),
        format!("$argon2id$v=19{COSTS}$cAStl2ExHaL92LUGnotERA"),
        format!("$argon2d$v=19{COSTS}{SALT_AND_HASH}"),
        format!("$argon2id$v=16{COSTS}{SALT_AND_HASH}"),
        format!("$argon2id{COSTS}{SALT_AND_HASH}"),
        format!("$scrypt$v=19{COSTS}{SALT_AND_HASH}"),
        in_a_hash("m=1048577,t=1"),
        in_a_hash("m=1048577,p=1"),
        in_a_hash("t=1,p=1"),
        // The right one for `pears`, but for the order, or for what is added.
        in_a_hash("t=1,m=8,p=1"),
        in_a_hash("m=8,m=8,t=1,p=1"),
        in_a_hash("m=8,t=1,p=1,keyid=Zm9v"),
    ] {
        assert!(
            !is_password(no_hash.as_bytes(), b"pears").unwrap(),
            "{no_hash}"
        );
    }
}

/// These costs would keep the script busy for hours, or take all the memory.
#[test]
fn a_hash_cannot_ask_for_more_than_this_would() {
    for costs in [
        "m=1048577,t=1,p=1",
        "m=1048576,t=5,p=1",
        "m=8,t=4294967295,p=1",
    ] {
        let hash = format!("$argon2id$v=19${costs}$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3g");
        let refused = is_password(hash.as_bytes(), b"pears").unwrap_err();
        assert!(matches!(refused, Error::ExpensivePasswordHash), "{costs}");
    }
}
