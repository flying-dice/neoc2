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
fn boxes_and_passwords_are_those_of_libsodium() {
    let key: Vec<u8> = (0..32).collect();
    let nonce: Vec<u8> = (0..24).collect();
    let sealed =
        b"\xb6\xa5\xc9\x53\x94\xa2\xe8\xd5\x08\x59\xda\xa9\x47\xdd\xb5\x37\x2e\x9a\x59\x3d\xb4";
    assert_eq!(open(sealed, &nonce, &key).unwrap(), b"pears");
    assert_eq!(seal(b"pears", &nonce, &key).unwrap(), sealed);

    let hash = b"$argon2id$v=19$m=8,t=1,p=1$cAStl2ExHaL92LUGnotERA$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM\0\0";
    assert!(is_password(hash, b"pears"));
}

#[test]
fn a_box_only_opens_as_it_was_sealed() {
    let key = new_key().unwrap();
    let (nonce, other_nonce) = (new_nonce().unwrap(), new_nonce().unwrap());
    assert_ne!(nonce, other_nonce);
    let sealed = seal(b"pears", &nonce, &key).unwrap();
    assert_eq!(open(&sealed, &nonce, &key).unwrap(), b"pears");
    assert_ne!(seal(b"pears", &other_nonce, &key).unwrap(), sealed);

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
    for (nonce, key) in [(&nonce[1..], &key[..]), (&nonce[..], &key[1..])] {
        let refused = seal(b"pears", nonce, key).unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::InvalidInput);
    }
}

/// With little memory, because the real amount takes minutes without optimisation.
#[test]
fn a_hash_knows_its_password() {
    let hash = hash_with(b"pears", 64, 1).unwrap();
    assert_eq!(hash.len(), 128);
    assert!(is_password(&hash, b"pears"));
    assert!(!is_password(&hash, b"plums"));
}

/// Each answer is that of Lute 1.0.0.
#[test]
fn a_text_is_a_hash_if_libsodium_can_read_it() {
    const SALT: &str = "$cAStl2ExHaL92LUGnotERA";
    const HASH: &str = "$CsiOZO7VchTHwEHsN+ee3quu7YJ49AUpGmQ2USqABgM";

    let with_costs = |costs| format!("$argon2id$v=19${costs}{SALT}{HASH}");
    let right = with_costs("m=8,t=1,p=1");
    for hash in [
        &right,
        // Of argon2i, with two lanes, with the shortest hash and salt, and with longer ones than libsodium makes.
        "$argon2i$v=19$m=8,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$RiUpY4FxSGw/AEdM22hFOylbqAZi6EXVaCZgjh4/KYc",
        "$argon2id$v=19$m=16,t=1,p=2$MDEyMzQ1Njc4OWFiY2RlZg$7zsGK139uzSoIhrwF81Y9oOjCIEuTVnBuoNqx8yklbA",
        "$argon2id$v=19$m=8,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$FlDfIE/o1qOkktzFIw/bdg",
        "$argon2id$v=19$m=8,t=1,p=1$MDEyMzQ1Njc$crYCurZzXxd/fjusQc544wiNXC8a/jOk5WfsYNW7XsY",
        "$argon2id$v=19$m=8,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$qM/E2gSXsfQ1UdQyLd5aHet0JoEIGulHb9q6GbAlgbK/oNWZIksuNNh+CVjxQtatzGtUIO0dyFtt09krWjxGZYU",
        "$argon2id$v=19$m=8,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmMA$v1xgoqs14FGTGAuz0uCbo2agtjgud65TUj5zDVSECRw",
    ] {
        assert!(is_password(hash.as_bytes(), b"pears"), "{hash}");
        assert!(!is_password(hash.as_bytes(), b"plums"), "{hash}");
    }
    for no_hash in [
        "",
        "pears",
        // Of argon2d, and with a hash that is too short.
        "$argon2d$v=19$m=8,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$6Iy68CliakdpoNAnofO/tGmfBQ7y6/olLLtF/2XkcJM",
        "$argon2id$v=19$m=8,t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$A9XgK3a37DhMEfOYi72i",
        &format!("$argon2id$v=19$m=8,t=1,p=1{SALT}"),
        &format!("$argon2id$v=19$m=8,t=1,p=1{SALT}$"),
        &format!("$argon2id$v=19$m=8,t=1,p=1${HASH}"),
        &format!("$argon2id$v=16$m=8,t=1,p=1{SALT}{HASH}"),
        &format!("$argon2id$m=8,t=1,p=1{SALT}{HASH}"),
        &with_costs("m=8,t=1"),
        &with_costs("t=1,m=8,p=1"),
        &with_costs("m=8,t=1,p=1,keyid=Zm9v"),
        &with_costs("m=08,t=1,p=1"),
        &with_costs("m=+8,t=1,p=1"),
        &with_costs("m=7,t=1,p=1"),
        &with_costs("m=8,t=0,p=1"),
        &with_costs("m=8,t=1,p=0"),
        &with_costs("m=4294967296,t=1,p=1"),
        &right[1..],
        &format!("{right}="),
        &format!("{right}$"),
        &"$".repeat(1000),
        // The last bits of the hash belong to no byte.
        &right.replace("ABgM", "ABgN"),
    ] {
        assert!(!is_password(no_hash.as_bytes(), b"pears"), "{no_hash}");
    }
}

/// The memory that a text asks for is only taken for one that can be a hash.
#[test]
fn a_salt_that_is_too_short_is_refused_with_the_text() {
    let with_salt =
        |salt| format!("$argon2id$v=19$m=1048576,t=1,p=1${salt}$FlDfIE/o1qOkktzFIw/bdg");
    assert!(read_hash(&with_salt("MDEyMzQ1Njc")).is_some());
    for salt in ["MDEyMzQ1Ng", "MA"] {
        assert!(read_hash(&with_salt(salt)).is_none(), "{salt}");
    }
}

/// Whether such a hash can be calculated depends on the memory of the computer, so this only reads it.
#[test]
fn the_highest_costs_are_costs() {
    let read = |memory: &str| {
        let text = format!(
            "$argon2id$v=19$m={memory},t=1,p=1$MDEyMzQ1Njc4OWFiY2RlZg$Jda1Pv/n3N5QF4BfcydA0q1/fbfiy38N3Mjo39gkETE"
        );
        read_hash(&text).map(|(argon2, ..)| argon2.params().m_cost())
    };
    assert_eq!(read("4294967295"), Some(u32::MAX));
    assert_eq!(read("4294967296"), None);
}
