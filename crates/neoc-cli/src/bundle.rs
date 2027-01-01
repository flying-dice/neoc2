//! A program in one file: its Luau files, the configurations with their aliases, and its data. `neoc bundle` makes one for
//! another `neoc`, and `neoc build` puts one into a copy of `neoc`.
//!
//! A bundle is never unpacked. Its paths are only names in memory, so none of them can lead to a file on the disk.

mod collect;
mod command;
mod executable;
mod files;
mod resolver;

use std::{
    collections::BTreeMap,
    io::{self, Read},
    ops::Range,
    sync::Arc,
};

use sha2::{Digest, Sha256};

pub use self::{
    command::{Form, run},
    executable::of_this_program,
    files::BundleFiles,
};

/// No source of Luau can start like this. The line ending shows if a program has changed those of the file on its way.
const MAGIC: &[u8; 16] = b"\x7fNEOC bundle 1\r\n";
const CHECKSUM_SIZE: usize = 32;

const MAX_FILES: usize = 10_000;
/// For one file.
const MAX_FILE_SIZE: usize = 32 << 20;
/// For all of a bundle.
const MAX_SIZE: usize = 256 << 20;
const MAX_PATH_SIZE: usize = 1000;
/// How many names a path can have.
const MAX_DEPTH: usize = 64;

/// What `require` finds data by, behind the whole name of its file: `./fruits.json` is the module `fruits.json.luau`.
const SUFFIX_OF_ASSET: &str = ".luau";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// A Luau file or a configuration, which `require` reads as it is.
    Source = 0,
    /// Data, which `require` gives a script as a text.
    Asset = 1,
}

/// One that is to come into a bundle.
struct File<'a> {
    kind: Kind,
    /// From the folder of the program, with `/` on every system.
    path: &'a str,
    content: &'a [u8],
}

/// Copies share the content.
#[derive(Clone)]
pub struct Bundle(Arc<Content>);

struct Content {
    /// The whole file.
    bytes: Vec<u8>,
    /// The path of the script that runs.
    main: String,
    /// By the path that `require` finds each by.
    entries: BTreeMap<String, Entry>,
}

struct Entry {
    kind: Kind,
    place: Range<usize>,
}

impl Bundle {
    /// Whether this file wants to be a bundle. It can still be a damaged one.
    pub fn is_one(file: &[u8]) -> bool {
        file.starts_with(MAGIC)
    }

    /// The first file is the script that runs.
    fn new(files: &[File<'_>]) -> Result<Self, String> {
        let mut body = Vec::new();
        body.extend(number(files.len())?);
        for File {
            kind,
            path,
            content,
        } in files
        {
            body.push(*kind as u8);
            body.extend(number(path.len())?);
            body.extend(number(content.len())?);
            body.extend(path.as_bytes());
            body.extend(*content);
        }
        let mut bytes = MAGIC.to_vec();
        bytes.extend(Sha256::digest(&body).iter());
        bytes.extend(body);
        // So nothing is ever written that cannot be read again.
        Self::parse(bytes)
    }

    /// Nothing is taken from the file before it is checked. The checksum finds damage. It does not say who made the file.
    pub fn parse(bytes: Vec<u8>) -> Result<Self, String> {
        if bytes.len() > MAX_SIZE {
            return Err(too_large(MAX_SIZE));
        }
        let mut reader = Reader {
            bytes: &bytes,
            at: 0,
        };
        if reader.take(MAGIC.len())? != MAGIC {
            return Err("it is no bundle that this neoc can read".to_owned());
        }
        let checksum = reader.take(CHECKSUM_SIZE)?;
        if !Sha256::digest(&bytes[reader.at..]).iter().eq(checksum) {
            return Err("the bundle is damaged: its checksum is another one".to_owned());
        }
        let count = reader.number()?;
        if !(1..=MAX_FILES).contains(&count) {
            return Err(format!("a bundle has from 1 to {MAX_FILES} files"));
        }
        let mut main = None;
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let kind = match reader.take(1)? {
                [0] => Kind::Source,
                [1] => Kind::Asset,
                _ => return Err("the bundle has an unknown kind of file".to_owned()),
            };
            let (path_size, size) = (reader.number()?, reader.number()?);
            let path = str::from_utf8(reader.take(path_size)?)
                .map_err(|_| "the bundle has a path that is not UTF-8")?;
            check_path(path)?;
            if size > MAX_FILE_SIZE {
                return Err(format!("{path}: it is larger than {MAX_FILE_SIZE} bytes"));
            }
            let start = reader.at;
            reader.take(size)?;
            let mut name = path.to_owned();
            if kind == Kind::Asset {
                name += SUFFIX_OF_ASSET;
            } else if main.is_none() {
                main = Some(name.clone());
            }
            if main.is_none() {
                return Err("the bundle does not start with a script".to_owned());
            }
            let place = start..reader.at;
            if entries.insert(name, Entry { kind, place }).is_some() {
                return Err(format!("the bundle has `{path}` twice"));
            }
        }
        if reader.at != bytes.len() {
            return Err("the bundle has more behind its last file".to_owned());
        }
        let main = main.ok_or("the bundle has no script")?;
        Ok(Self(Arc::new(Content {
            bytes,
            main,
            entries,
        })))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0.bytes
    }

    /// The name by which the VM knows the script that runs, as if `neoc` ran it in the folder of the program.
    pub fn name_of_main(&self) -> String {
        name_of(&self.0.main)
    }

    pub fn source_of_main(&self) -> &[u8] {
        let entry = &self.0.entries[&self.0.main];
        &self.0.bytes[entry.place.clone()]
    }

    fn get(&self, path: &str) -> Option<(Kind, &[u8])> {
        let entry = self.0.entries.get(path)?;
        Some((entry.kind, &self.0.bytes[entry.place.clone()]))
    }

    fn is_folder(&self, path: &str) -> bool {
        let start = format!("{path}/");
        let mut behind = self.0.entries.range(start.clone()..);
        behind
            .next()
            .is_some_and(|(first, _)| first.starts_with(&start))
    }

    /// A line for each file, for whoever wants to know what is inside.
    fn lines(&self) -> Vec<String> {
        let entries = self.0.entries.iter();
        let lines = entries.map(|(path, entry)| {
            let (kind, path) = match entry.kind {
                Kind::Asset => ("asset ", path.strip_suffix(SUFFIX_OF_ASSET).unwrap_or(path)),
                Kind::Source if *path == self.0.main => ("script", &**path),
                Kind::Source => ("file  ", &**path),
            };
            format!("  {kind}  {path}, {} bytes", entry.place.len())
        });
        lines.collect()
    }
}

fn too_large(limit: usize) -> String {
    format!("the bundle is larger than {limit} bytes")
}

/// Reads a script or a bundle. Only a bundle has a limit.
pub fn read(file: impl Read) -> io::Result<Vec<u8>> {
    read_with_limit(MAX_SIZE, file)
}

fn read_with_limit(limit: usize, mut file: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.by_ref()
        .take(MAGIC.len() as u64)
        .read_to_end(&mut bytes)?;
    if Bundle::is_one(&bytes) {
        return read_within(limit, bytes, file);
    }
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Adds the rest of the file to its first bytes. It counts what it reads, because a file can grow, and a device has no size. The
/// memory for the bytes stays within the limit too, which `read_to_end` could exceed by doubling it. With the first bytes, it takes
/// at most one more than the limit, which shows that the file is too large.
fn read_within(limit: usize, mut bytes: Vec<u8>, file: impl Read) -> io::Result<Vec<u8>> {
    let mut file = file.take((limit + 1).saturating_sub(bytes.len()) as u64);
    let mut part = vec![0; 64 << 10];
    loop {
        let size = match file.read(&mut part) {
            Ok(size) => size,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        let needed = bytes.len() + size;
        if needed > limit {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                too_large(limit),
            ));
        }
        if size == 0 {
            return Ok(bytes);
        }
        if needed > bytes.capacity() {
            let capacity = needed.max(2 * bytes.capacity()).min(limit);
            bytes.reserve_exact(capacity - bytes.len());
        }
        bytes.extend_from_slice(&part[..size]);
    }
}

fn name_of(path: &str) -> String {
    format!("./{path}")
}

/// Every number in a bundle has four bytes, the lowest first.
fn number(number: usize) -> Result<[u8; 4], String> {
    let number = u32::try_from(number);
    number
        .map(u32::to_le_bytes)
        .map_err(|_| "it is too large for a bundle".to_owned())
}

/// Whether this can be the path of a file in a bundle. It must mean the same on every system, and have only one way to write it.
fn check_path(path: &str) -> Result<(), String> {
    let is_name = |name: &str| {
        let is_odd = |letter: char| letter.is_control() || matches!(letter, '\\' | ':');
        !matches!(name, "" | "." | "..") && !name.contains(is_odd)
    };
    if path.len() > MAX_PATH_SIZE || path.split('/').count() > MAX_DEPTH {
        return Err(format!(
            "a path in a bundle has at most {MAX_PATH_SIZE} bytes and {MAX_DEPTH} names"
        ));
    }
    if !path.split('/').all(is_name) {
        return Err(format!(
            "`{}` cannot be a path in a bundle, because it does not work on every system",
            path.escape_debug()
        ));
    }
    Ok(())
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, size: usize) -> Result<&'a [u8], String> {
        let rest = &self.bytes[self.at..];
        let taken = rest.get(..size).ok_or("the bundle ends too early")?;
        self.at += size;
        Ok(taken)
    }

    fn number(&mut self) -> Result<usize, String> {
        let mut number = [0; 4];
        number.copy_from_slice(self.take(4)?);
        usize::try_from(u32::from_le_bytes(number)).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source<'a>(path: &'a str, content: &'a str) -> File<'a> {
        File {
            kind: Kind::Source,
            path,
            content: content.as_bytes(),
        }
    }

    fn asset<'a>(path: &'a str, content: &'a [u8]) -> File<'a> {
        File {
            kind: Kind::Asset,
            path,
            content,
        }
    }

    fn problem(bytes: Vec<u8>) -> String {
        Bundle::parse(bytes).err().unwrap()
    }

    /// With the right checksum for this body, so that only the body can be wrong.
    fn with_body(body: &[u8]) -> Vec<u8> {
        let checksum = Vec::from_iter(Sha256::digest(body).iter().copied());
        [&MAGIC[..], &checksum, body].concat()
    }

    #[test]
    fn what_comes_in_comes_out() {
        let files = [
            source("src/main.luau", "return 1"),
            asset("data/a.bin", b"\0\xff"),
            source("data/a.luau", ""),
        ];
        let bundle = Bundle::new(&files).unwrap();
        assert!(Bundle::is_one(bundle.bytes()));
        let again = Bundle::parse(bundle.bytes().to_vec()).unwrap();
        assert_eq!(again.name_of_main(), "./src/main.luau");
        assert_eq!(again.source_of_main(), b"return 1");
        assert_eq!(
            again.get("data/a.bin.luau"),
            Some((Kind::Asset, &b"\0\xff"[..]))
        );
        assert_eq!(again.get("data/a.luau"), Some((Kind::Source, &b""[..])));
        assert_eq!(again.get("data/a.bin"), None);
        for (path, is_folder) in [("src", true), ("data", true), ("dat", false), ("", false)] {
            assert_eq!(again.is_folder(path), is_folder, "{path}");
        }
        assert!(!Bundle::is_one(b"print('NEOC bundle 1')"));
    }

    #[test]
    fn a_bundle_is_read_only_up_to_its_limit() {
        let limit = 200_000;
        let content = vec![1; limit];
        let bytes = read_within(limit, Vec::new(), &content[..]).unwrap();
        assert_eq!(bytes, content);
        assert!(bytes.capacity() <= limit, "{}", bytes.capacity());
        let longer = (&content[..]).chain(&b"1"[..]);
        let error = read_within(limit, Vec::new(), longer).unwrap_err();
        assert_eq!(error.to_string(), too_large(limit));
    }

    #[test]
    fn at_most_one_byte_more_than_the_limit_is_read() {
        const MANY: u64 = 1 << 30;
        // Within the first part, at its end, and behind it.
        for limit in [100, 64 << 10, 200_000] {
            // It has far more than the limit, and fills every part. `Take` counts what is left.
            let mut file = (&MAGIC[..]).chain(io::repeat(0)).take(MANY);
            let error = read_with_limit(limit, &mut file).unwrap_err();
            assert_eq!(error.to_string(), too_large(limit));
            assert_eq!(MANY - file.limit(), limit as u64 + 1);
        }
        // The first bytes can be too many already.
        let error = read_within(3, b"1234".to_vec(), io::empty()).unwrap_err();
        assert_eq!(error.to_string(), too_large(3));
    }

    #[test]
    fn a_script_is_read_as_it_is() {
        let long = b"-- a script\n".repeat(20_000);
        for script in [&b""[..], b"return 1", &MAGIC[..5], &long] {
            assert_eq!(read(script).unwrap(), script);
        }
    }

    #[test]
    fn a_damaged_bundle_is_refused() {
        let bundle = Bundle::new(&[source("main.luau", "return 1")]).unwrap();
        let bytes = bundle.bytes();
        for end in 0..bytes.len() {
            problem(bytes[..end].to_vec());
        }
        for place in 0..bytes.len() {
            let mut bytes = bytes.to_vec();
            bytes[place] ^= 1;
            problem(bytes);
        }
        problem([bytes, b"\n"].concat());
    }

    #[test]
    fn a_bundle_that_is_wrong_on_purpose_is_refused() {
        let largest = u32::MAX.to_le_bytes();
        let one = 1_u32.to_le_bytes();
        let none = 0_u32.to_le_bytes();
        for (body, expected) in [
            (none.to_vec(), "from 1 to"),
            (largest.to_vec(), "from 1 to"),
            ([&one[..], b"\x02"].concat(), "unknown kind"),
            (
                [&one[..], b"\0", &largest, &none].concat(),
                "ends too early",
            ),
            (
                [&one[..], b"\0", &one, &largest, b"a"].concat(),
                "is larger than",
            ),
            (
                [&one[..], b"\0", &one, &one, b"a"].concat(),
                "ends too early",
            ),
            ([&one[..], b"\0", &one, &none, b"\xff"].concat(), "UTF-8"),
            (
                [&one[..], b"\0", &one, &none, b"a", b"b"].concat(),
                "more behind",
            ),
            (
                [&one[..], b"\x01", &one, &none, b"a"].concat(),
                "start with a script",
            ),
        ] {
            let problem = problem(with_body(&body));
            assert!(problem.contains(expected), "{problem}, not {expected}");
        }
    }

    #[test]
    fn a_path_cannot_lead_anywhere_else() {
        for path in [
            "", "/a", "a/", "a//b", ".", "..", "../a", "a/../b", "./a", "a\\b", "C:a", "a\0b",
            "a\nb",
        ] {
            assert!(Bundle::new(&[source(path, "")]).is_err(), "{path:?}");
        }
        assert!(Bundle::new(&[source(&"a/".repeat(MAX_DEPTH), "")]).is_err());
        assert!(Bundle::new(&[source(&"a".repeat(MAX_PATH_SIZE + 1), "")]).is_err());
        for path in ["a", "...", ".luaurc", "the shop/\u{fc}.luau", "@rust/a"] {
            assert!(Bundle::new(&[source(path, "")]).is_ok(), "{path:?}");
        }
    }

    #[test]
    fn two_files_cannot_have_one_name() {
        let main = || source("main.luau", "");
        assert!(Bundle::new(&[main(), main()]).is_err());
        let files = [main(), source("a.json.luau", ""), asset("a.json", b"")];
        assert!(Bundle::new(&files).is_err());
    }
}
