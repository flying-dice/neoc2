## Signatures that a native module of `lute` does not have

| signatures | count |
|---|---|
| of the bindings | 84 |
| of the native module | 46 |
| not in it, for what it cannot do with objects | 15 |
| not in it, for several results | 3 |
| not in it, for a 64-bit integer in an `Option` | 0 |
| not in it, for `async` | 20 |
| not in it, for a value of any type | 0 |
| not in it, for something else | 0 |

- `lute::Error::CurrentDirectory` `(std::io::Error) -> lute::Error`: a native module cannot take `std::io::Error`: the crate has no public name for the type
- `lute::Error::ExecutablePath` `(std::io::Error) -> lute::Error`: a native module cannot take `std::io::Error`: the crate has no public name for the type
- `lute::Error::File` `(std::io::Error) -> lute::Error`: a native module cannot take `std::io::Error`: the crate has no public name for the type
- `lute::Error::HostName` `(std::io::Error) -> lute::Error`: a native module cannot take `std::io::Error`: the crate has no public name for the type
- `lute::Error::ProgramOutput` `(std::io::Error) -> lute::Error`: a native module cannot take `std::io::Error`: the crate has no public name for the type
- `lute::Error::Random` `(getrandom::error::Error) -> lute::Error`: a native module cannot take `getrandom::error::Error`: the crate has no public name for the type
- `lute::Error::Reading` `(std::io::Error) -> lute::Error`: a native module cannot take `std::io::Error`: the crate has no public name for the type
- `lute::Error::Spawning` `(std::io::Error) -> lute::Error`: a native module cannot take `std::io::Error`: the crate has no public name for the type
- `lute::Error::Stdin` `(std::io::Error) -> lute::Error`: a native module cannot take `std::io::Error`: the crate has no public name for the type
- `lute::Error::Stdout` `(std::io::Error) -> lute::Error`: a native module cannot take `std::io::Error`: the crate has no public name for the type
- `lute::Error::SystemInformation` `(std::io::Error) -> lute::Error`: a native module cannot take `std::io::Error`: the crate has no public name for the type
- `lute::Error::TemporaryDirectory` `(std::io::Error) -> lute::Error`: a native module cannot take `std::io::Error`: the crate has no public name for the type
- `lute::Error::Waiting` `(std::io::Error) -> lute::Error`: a native module cannot take `std::io::Error`: the crate has no public name for the type
- `lute::Error::Writing` `(std::io::Error) -> lute::Error`: a native module cannot take `std::io::Error`: the crate has no public name for the type
- `lute::Error::kind` `(&lute::Error) -> ErrorKind`: a native module cannot return `ErrorKind`: the crate has no public name for the type
- `lute::fs::close` `(usize) -> (), or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::fs::copy` `(&[u8], &[u8]) -> (), or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::fs::create_directory` `(&[u8]) -> (), or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::fs::exists` `(&[u8]) -> bool, or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::fs::file_type` `(&[u8]) -> String, or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::fs::has_changes` `(usize) -> bool, or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::fs::link` `(&[u8], &[u8]) -> (), or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::fs::list_directory` `(&[u8]) -> Vec<Vec<u8>>, or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::fs::metadata` `(&[u8]) -> ((String, f64), (bool, Vec<String>)), or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::fs::read` `(usize) -> Vec<u8>, or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::fs::remove` `(&[u8]) -> (), or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::fs::remove_directory` `(&[u8]) -> (), or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::fs::request_file` `(&[u8], &[u8], &[u8], Vec<&[u8]>) -> ((Vec<u8>, u32), Vec<Vec<u8>>), or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::fs::symlink` `(&[u8], &[u8]) -> (), or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::fs::take_changes` `(usize) -> ((Vec<String>, Vec<String>), (Vec<Vec<u8>>, Vec<String>)), or an error by its kind, else 'error'`: a native module cannot return `((Vec<String>, Vec<String>), (Vec<Vec<u8>>, Vec<String>))`
- `lute::fs::write` `(usize, &[u8]) -> (), or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::net_client::next_event` `(usize) -> (String, (Vec<u8>, u16)), or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::net_client::request` `(&[u8], &[u8], &[u8], Vec<&[u8]>) -> ((Vec<u8>, u32), Vec<Vec<u8>>), or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::net_client::wait_for_connection` `(usize) -> (), or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::net_server::listen` `(&[u8], u16, bool, bool, Vec<&[u8]>) -> (usize, u16), or an error by its kind, else 'error'`: a native module cannot return `(usize, u16)`
- `lute::net_server::next_event` `(usize) -> ((String, usize), (Vec<u8>, u16)), or an error by its kind, else 'error'`: a native module cannot run an `async` function
- `lute::net_server::request` `(usize) -> ((Vec<u8>, Vec<u8>), (Vec<u8>, (Vec<Vec<u8>>, Vec<Vec<u8>>))), or an error by its kind, else 'error'`: a native module cannot return `((Vec<u8>, Vec<u8>), (Vec<u8>, (Vec<Vec<u8>>, Vec<Vec<u8>>)))`
- `lute::process::finish` `(usize) -> ((Option<i32>, Option<i32>), (Vec<u8>, Vec<u8>)), or an error by its kind, else 'error'`: a native module cannot run an `async` function
