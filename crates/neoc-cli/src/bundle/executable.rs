//! A copy of `neoc` with a bundle behind it, which runs that and nothing else.
//!
//! [`PLACE`] says where the bundle is. So `neoc` itself knows without opening a file that it has none, and starts no slower.

use std::{
    env, fs,
    io::{self, Read, Seek, SeekFrom},
    path::PathBuf,
    ptr,
};

use super::{Bundle, MAX_SIZE};

/// Whether `neoc build` has been tried on this system. Elsewhere, such as on macOS with its signatures, the system could refuse to run a program
/// that has more behind it.
pub const IS_SUPPORTED: bool = cfg!(any(target_os = "linux", windows));

const MARK_SIZE: usize = 32;
const PLACE_SIZE: usize = MARK_SIZE + 2 * size_of::<u64>();

/// A text that is nowhere else in the program, and behind it where the bundle starts and how long it is. `neoc` itself has zeros there.
#[used]
static PLACE: [u8; PLACE_SIZE] =
    *b"neoc: place of its own program >\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";

/// The one in this program.
fn place() -> [u8; PLACE_SIZE] {
    // SAFETY: it is a reference, so it is valid. The compiler must not take the zeros for granted, because they change in the finished file.
    unsafe { ptr::read_volatile(&PLACE) }
}

/// The bundle that this program is made for. `None` in `neoc` itself. If it cannot be read, this is an error, and the
/// program must not go on as `neoc`, whose arguments mean something else.
pub fn of_this_program() -> Result<Option<Bundle>, String> {
    let place = place();
    let (start, size) = place[MARK_SIZE..].split_at(size_of::<u64>());
    let number = |bytes: &[u8]| {
        bytes
            .iter()
            .rfold(0, |high, low| high << 8 | u64::from(*low))
    };
    let (start, size) = (number(start), number(size));
    if (start, size) == (0, 0) {
        return Ok(None);
    }
    let bundle = read_behind(start, size).map_err(|error| error.to_string());
    let bundle = bundle.and_then(Bundle::parse);
    bundle
        .map(Some)
        .map_err(|problem| format!("this program cannot read its own scripts: {problem}"))
}

fn read_behind(start: u64, size: u64) -> io::Result<Vec<u8>> {
    if size > MAX_SIZE as u64 {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let mut file = fs::File::open(path_of_this_program()?)?;
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(size).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(bytes)
}

/// On Linux this is the program itself, also if its file was replaced or deleted since it started.
fn path_of_this_program() -> io::Result<PathBuf> {
    if cfg!(target_os = "linux") {
        Ok("/proc/self/exe".into())
    } else {
        env::current_exe()
    }
}

/// A program for this system that runs the bundle: this `neoc`, with the bundle behind it.
pub fn program_with(bundle: &Bundle) -> Result<Vec<u8>, String> {
    let program = path_of_this_program().and_then(fs::read);
    let program = program.map_err(|error| format!("neoc cannot read itself: {error}"))?;
    append(program, bundle.bytes())
}

fn append(mut program: Vec<u8>, bundle: &[u8]) -> Result<Vec<u8>, String> {
    let place = place();
    let mut places = program.windows(PLACE_SIZE).enumerate();
    let mut next_place = || places.find(|(_, bytes)| *bytes == place).map(|(at, _)| at);
    let (Some(at), None) = (next_place(), next_place()) else {
        return Err("this neoc was changed after it was built, so it cannot build others".into());
    };
    let (start, size) = (program.len() as u64, bundle.len() as u64);
    let numbers = [start.to_le_bytes(), size.to_le_bytes()].concat();
    program[at + MARK_SIZE..at + PLACE_SIZE].copy_from_slice(&numbers);
    program.extend(bundle);
    Ok(program)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_says_where_its_bundle_is() {
        let program = [b"before", &place()[..], b"after"].concat();
        let built = append(program.clone(), b"bundle").unwrap();
        assert_eq!(built.len(), program.len() + 6);
        assert!(built.ends_with(b"afterbundle"));
        let numbers = &built[6 + MARK_SIZE..6 + PLACE_SIZE];
        let expected = [(program.len() as u64).to_le_bytes(), 6_u64.to_le_bytes()].concat();
        assert_eq!(numbers, expected);
        // What is built is no `neoc` that can build another.
        assert!(append(built, b"bundle").is_err());
    }

    #[test]
    fn only_a_neoc_with_one_place_can_be_copied() {
        assert!(append(b"no neoc".to_vec(), b"").is_err());
        assert!(append([place(), place()].concat(), b"").is_err());
    }

    /// Also that the text is not in this program a second time, such as in its code.
    #[test]
    fn this_program_can_be_copied_and_has_no_bundle() {
        assert!(of_this_program().unwrap().is_none());
        let bundle = Bundle::new(&[crate::bundle::File {
            kind: crate::bundle::Kind::Source,
            path: "main.luau",
            content: b"",
        }]);
        let bundle = bundle.unwrap();
        let program = program_with(&bundle).unwrap();
        assert!(program.ends_with(bundle.bytes()));
    }
}
