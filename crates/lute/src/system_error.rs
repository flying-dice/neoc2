//! What the system says when something fails, in the words of libuv, which Lute has them from. Rust's own differ by system.

use std::io;

/// Such as "no such file or directory", without the number.
pub(crate) fn words(error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(code) => words_for_code(code),
        None => match error.kind() {
            // Rust refuses some things before it asks the system, such as a path with a zero byte.
            io::ErrorKind::ArgumentListTooLong => "argument list too long".into(),
            io::ErrorKind::InvalidInput => "invalid argument".into(),
            io::ErrorKind::NotFound => "no such file or directory".into(),
            io::ErrorKind::FileTooLarge => "file too large".into(),
            io::ErrorKind::IsADirectory => "illegal operation on a directory".into(),
            io::ErrorKind::NotADirectory => "not a directory".into(),
            _ => error.to_string(),
        },
    }
}

// Windows has the same code for several things. libuv tells them apart by what was asked for, so these do too.

/// As `fs__read` in libuv: that access is denied means that the file is only open to write.
#[cfg(windows)]
pub(crate) fn words_when_reading(error: &io::Error) -> String {
    use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;

    match code_of(error) {
        Some(ERROR_ACCESS_DENIED) => BAD_FILE_DESCRIPTOR.into(),
        _ => words(error),
    }
}

/// As `fs__write` in libuv: the file is only open to read, or it is a pipe that nobody reads from. While reading from a pipe,
/// the last two codes mean its end, and that there is nothing in it yet.
#[cfg(windows)]
pub(crate) fn words_when_writing(error: &io::Error) -> String {
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_NO_DATA};

    match code_of(error) {
        Some(ERROR_ACCESS_DENIED) => BAD_FILE_DESCRIPTOR.into(),
        Some(ERROR_BROKEN_PIPE | ERROR_NO_DATA) => "broken pipe".into(),
        _ => words(error),
    }
}

#[cfg(windows)]
const BAD_FILE_DESCRIPTOR: &str = "bad file descriptor";

/// A folder cannot be emptied like a file. Rust opens it first and then sets its size to 0, for which Windows has this code. libuv has another
/// one for the same, because it asks Windows to empty the file while opening it. A script that uses the crate itself gets the code of
/// Unix with it, `is_a_directory`.
#[cfg(windows)]
pub(crate) fn when_opening(error: io::Error) -> io::Error {
    use windows_sys::Win32::Foundation::ERROR_INVALID_PARAMETER;

    match code_of(&error) {
        Some(ERROR_INVALID_PARAMETER) => io::ErrorKind::IsADirectory.into(),
        _ => error,
    }
}

#[cfg(windows)]
fn code_of(error: &io::Error) -> Option<u32> {
    error.raw_os_error().map(i32::cast_unsigned)
}

/// Other systems have a code for each.
#[cfg(not(windows))]
mod unambiguous {
    use std::io;

    pub(crate) use super::{words as words_when_reading, words as words_when_writing};

    pub(crate) fn when_opening(error: io::Error) -> io::Error {
        error
    }
}
#[cfg(not(windows))]
pub(crate) use unambiguous::{when_opening, words_when_reading, words_when_writing};

/// `UV_ERRNO_MAP` in libuv's `uv.h`, without what only happens when a name is looked up in the network.
#[cfg(unix)]
fn words_for_code(code: i32) -> String {
    use libc::*;

    let words = match code {
        E2BIG => "argument list too long",
        EACCES => "permission denied",
        EADDRINUSE => "address already in use",
        EADDRNOTAVAIL => "address not available",
        EAFNOSUPPORT => "address family not supported",
        EAGAIN => "resource temporarily unavailable",
        EALREADY => "connection already in progress",
        EBADF => "bad file descriptor",
        EBUSY => "resource busy or locked",
        ECANCELED => "operation canceled",
        ECONNABORTED => "software caused connection abort",
        ECONNREFUSED => "connection refused",
        ECONNRESET => "connection reset by peer",
        EDESTADDRREQ => "destination address required",
        EEXIST => "file already exists",
        EFAULT => "bad address in system call argument",
        EFBIG => "file too large",
        #[cfg(target_vendor = "apple")]
        EFTYPE => "inappropriate file type or format",
        EHOSTDOWN => "host is down",
        EHOSTUNREACH => "host is unreachable",
        EILSEQ => "illegal byte sequence",
        EINTR => "interrupted system call",
        EINVAL => "invalid argument",
        EIO => "i/o error",
        EISCONN => "socket is already connected",
        EISDIR => "illegal operation on a directory",
        ELOOP => "too many symbolic links encountered",
        EMFILE => "too many open files",
        EMLINK => "too many links",
        EMSGSIZE => "message too long",
        ENAMETOOLONG => "name too long",
        ENETDOWN => "network is down",
        ENETUNREACH => "network is unreachable",
        ENFILE => "file table overflow",
        ENOBUFS => "no buffer space available",
        ENODATA => "no data available",
        ENODEV => "no such device",
        ENOENT => "no such file or directory",
        ENOEXEC => "exec format error",
        ENOMEM => "not enough memory",
        #[cfg(target_os = "linux")]
        ENONET => "machine is not on the network",
        ENOPROTOOPT => "protocol not available",
        ENOSPC => "no space left on device",
        ENOSYS => "function not implemented",
        ENOTCONN => "socket is not connected",
        ENOTDIR => "not a directory",
        ENOTEMPTY => "directory not empty",
        ENOTSOCK => "socket operation on non-socket",
        ENOTSUP => "operation not supported on socket",
        ENOTTY => "inappropriate ioctl for device",
        ENXIO => "no such device or address",
        EOVERFLOW => "value too large for defined data type",
        EPERM => "operation not permitted",
        EPIPE => "broken pipe",
        EPROTO => "protocol error",
        EPROTONOSUPPORT => "protocol not supported",
        EPROTOTYPE => "protocol wrong type for socket",
        ERANGE => "result too large",
        #[cfg(target_os = "linux")]
        EREMOTEIO => "remote I/O error",
        EROFS => "read-only file system",
        ESHUTDOWN => "cannot send after transport endpoint shutdown",
        ESOCKTNOSUPPORT => "socket type not supported",
        ESPIPE => "invalid seek",
        ESRCH => "no such process",
        ETIMEDOUT => "connection timed out",
        ETXTBSY => "text file is busy",
        #[cfg(target_os = "linux")]
        EUNATCH => "protocol driver not attached",
        EXDEV => "cross-device link not permitted",
        _ => return format!("Unknown system error -{code}"),
    };
    words.into()
}

/// libuv gives each error of Windows the words of one of Unix: `uv_translate_sys_error` in its `src/win/error.c`. Those of its
/// sockets have a type of their own.
#[cfg(windows)]
fn words_for_code(code: i32) -> String {
    use windows_sys::Win32::{Foundation::*, Networking::WinSock::*};

    let words = match code.cast_unsigned() {
        ERROR_META_EXPANSION_TOO_LONG => "argument list too long",
        ERROR_ELEVATION_REQUIRED | ERROR_CANT_ACCESS_FILE => "permission denied",
        ERROR_ADDRESS_ALREADY_ASSOCIATED => "address already in use",
        ERROR_NO_DATA => "resource temporarily unavailable",
        ERROR_INVALID_FLAGS | ERROR_INVALID_HANDLE => BAD_FILE_DESCRIPTOR,
        ERROR_LOCK_VIOLATION | ERROR_PIPE_BUSY | ERROR_SHARING_VIOLATION => {
            "resource busy or locked"
        }
        ERROR_OPERATION_ABORTED => "operation canceled",
        ERROR_NO_UNICODE_TRANSLATION => "invalid Unicode character",
        ERROR_CONNECTION_ABORTED => "software caused connection abort",
        ERROR_CONNECTION_REFUSED => "connection refused",
        ERROR_NETNAME_DELETED => "connection reset by peer",
        ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS => "file already exists",
        ERROR_NOACCESS => "bad address in system call argument",
        ERROR_BAD_EXE_FORMAT => "inappropriate file type or format",
        ERROR_HOST_UNREACHABLE => "host is unreachable",
        ERROR_INSUFFICIENT_BUFFER
        | ERROR_INVALID_DATA
        | ERROR_INVALID_PARAMETER
        | ERROR_SYMLINK_NOT_SUPPORTED => "invalid argument",
        ERROR_BEGINNING_OF_MEDIA
        | ERROR_BUS_RESET
        | ERROR_CRC
        | ERROR_DEVICE_DOOR_OPEN
        | ERROR_DEVICE_REQUIRES_CLEANING
        | ERROR_DISK_CORRUPT
        | ERROR_EOM_OVERFLOW
        | ERROR_FILEMARK_DETECTED
        | ERROR_GEN_FAILURE
        | ERROR_INVALID_BLOCK_LENGTH
        | ERROR_IO_DEVICE
        | ERROR_NO_DATA_DETECTED
        | ERROR_NO_SIGNAL_SENT
        | ERROR_OPEN_FAILED
        | ERROR_SETMARK_DETECTED
        | ERROR_SIGNAL_REFUSED => "i/o error",
        ERROR_INVALID_FUNCTION => "illegal operation on a directory",
        ERROR_CANT_RESOLVE_FILENAME => "too many symbolic links encountered",
        ERROR_TOO_MANY_OPEN_FILES => "too many open files",
        ERROR_BUFFER_OVERFLOW | ERROR_FILENAME_EXCED_RANGE => "name too long",
        ERROR_NETWORK_UNREACHABLE => "network is unreachable",
        ERROR_BAD_PATHNAME
        | ERROR_DIRECTORY
        | ERROR_ENVVAR_NOT_FOUND
        | ERROR_FILE_NOT_FOUND
        | ERROR_INVALID_NAME
        | ERROR_INVALID_DRIVE
        | ERROR_INVALID_REPARSE_DATA
        | ERROR_MOD_NOT_FOUND
        | ERROR_PATH_NOT_FOUND => "no such file or directory",
        ERROR_NOT_ENOUGH_MEMORY | ERROR_OUTOFMEMORY => "not enough memory",
        ERROR_CANNOT_MAKE
        | ERROR_DISK_FULL
        | ERROR_EA_TABLE_FULL
        | ERROR_END_OF_MEDIA
        | ERROR_HANDLE_DISK_FULL => "no space left on device",
        ERROR_NOT_CONNECTED => "socket is not connected",
        ERROR_DIR_NOT_EMPTY => "directory not empty",
        ERROR_NOT_SUPPORTED => "operation not supported on socket",
        ERROR_BROKEN_PIPE => "end of file",
        ERROR_ACCESS_DENIED | ERROR_PRIVILEGE_NOT_HELD => "operation not permitted",
        ERROR_BAD_PIPE | ERROR_PIPE_NOT_CONNECTED => "broken pipe",
        ERROR_WRITE_PROTECT => "read-only file system",
        ERROR_SEM_TIMEOUT => "connection timed out",
        ERROR_NOT_SAME_DEVICE => "cross-device link not permitted",
        _ => match code {
            WSAEACCES => "permission denied",
            WSAEADDRINUSE => "address already in use",
            WSAEADDRNOTAVAIL => "address not available",
            WSAEAFNOSUPPORT => "address family not supported",
            WSAEWOULDBLOCK => "resource temporarily unavailable",
            WSAEALREADY => "connection already in progress",
            WSAEINTR => "operation canceled",
            WSAECONNABORTED => "software caused connection abort",
            WSAECONNREFUSED => "connection refused",
            WSAECONNRESET => "connection reset by peer",
            WSAEFAULT => "bad address in system call argument",
            WSAEHOSTUNREACH => "host is unreachable",
            WSAEINVAL | WSAEPFNOSUPPORT => "invalid argument",
            WSAEISCONN => "socket is already connected",
            WSAEMFILE => "too many open files",
            WSAEMSGSIZE => "message too long",
            WSAENETUNREACH => "network is unreachable",
            WSAENOBUFS => "no buffer space available",
            WSAHOST_NOT_FOUND | WSANO_DATA => "no such file or directory",
            WSAENOTCONN => "socket is not connected",
            WSAENOTSOCK => "socket operation on non-socket",
            WSAESHUTDOWN => "broken pipe",
            WSAEPROTONOSUPPORT => "protocol not supported",
            WSAESOCKTNOSUPPORT => "socket type not supported",
            WSAETIMEDOUT => "connection timed out",
            _ => "unknown error",
        },
    };
    words.into()
}

#[cfg(not(any(unix, windows)))]
fn words_for_code(code: i32) -> String {
    format!("Unknown system error {code}")
}
