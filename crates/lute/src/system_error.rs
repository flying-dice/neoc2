//! What the system says when something fails, in the words of libuv, which Lute has them from. Rust's own differ by system.

use std::io;

/// Such as "no such file or directory", without the number.
pub(crate) fn words(error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(code) => words_for_code(code),
        None => match error.kind() {
            // Rust refuses a path with a zero byte before it asks the system.
            io::ErrorKind::InvalidInput => "invalid argument".into(),
            io::ErrorKind::FileTooLarge => "file too large".into(),
            io::ErrorKind::IsADirectory => "illegal operation on a directory".into(),
            io::ErrorKind::NotADirectory => "not a directory".into(),
            _ => error.to_string(),
        },
    }
}

/// The actual error, if this is the one of Windows with this code. libuv does so where the code alone says too little.
pub(crate) fn on_windows(error: io::Error, code: i32, actual: impl Into<io::Error>) -> io::Error {
    if cfg!(windows) && error.raw_os_error() == Some(code) {
        actual.into()
    } else {
        error
    }
}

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

/// libuv gives each error of Windows the words of one of Unix: `uv_translate_sys_error` in its `src/win/error.c`. The numbers are those of
/// `winerror.h`, from 10000 on those of its sockets.
#[cfg(not(unix))]
fn words_for_code(code: i32) -> String {
    let words = match code {
        740 | 1920 | 10013 => "permission denied",
        1227 | 10048 => "address already in use",
        10049 => "address not available",
        10047 => "address family not supported",
        232 | 10035 => "resource temporarily unavailable",
        10037 => "connection already in progress",
        6 | 1004 => "bad file descriptor",
        32 | 33 | 231 => "resource busy or locked",
        995 | 10004 => "operation canceled",
        1113 => "invalid Unicode character",
        1236 | 10053 => "software caused connection abort",
        1225 | 10061 => "connection refused",
        64 | 10054 => "connection reset by peer",
        80 | 183 => "file already exists",
        998 | 10014 => "bad address in system call argument",
        1232 | 10065 => "host is unreachable",
        13 | 87 | 122 | 1464 | 10022 | 10046 => "invalid argument",
        23
        | 31
        | 110
        | 156
        | 205
        | 1101..=1104
        | 1106
        | 1111
        | 1117
        | 1129
        | 1165
        | 1166
        | 1393 => "i/o error",
        10056 => "socket is already connected",
        1 => "illegal operation on a directory",
        1921 => "too many symbolic links encountered",
        4 | 10024 => "too many open files",
        10040 => "message too long",
        111 | 206 => "name too long",
        1231 | 10051 => "network is unreachable",
        10055 => "no buffer space available",
        2 | 3 | 15 | 123 | 126 | 161 | 203 | 267 | 4392 | 11001 | 11004 => {
            "no such file or directory"
        }
        8 | 14 => "not enough memory",
        39 | 82 | 112 | 277 | 1100 => "no space left on device",
        2250 | 10057 => "socket is not connected",
        145 => "directory not empty",
        10038 => "socket operation on non-socket",
        50 => "operation not supported on socket",
        109 => "end of file",
        5 | 1314 => "operation not permitted",
        230 | 233 | 10058 => "broken pipe",
        10043 => "protocol not supported",
        19 => "read-only file system",
        121 | 10060 => "connection timed out",
        17 => "cross-device link not permitted",
        208 => "argument list too long",
        10044 => "socket type not supported",
        193 => "inappropriate file type or format",
        _ => "unknown error",
    };
    words.into()
}
