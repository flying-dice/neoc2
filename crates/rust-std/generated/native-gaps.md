## Signatures that a native module of `std` does not have

| signatures | count |
|---|---|
| of the bindings | 1906 |
| of the native module | 1893 |
| not in it, for what it cannot do with objects | 11 |
| not in it, for several results | 0 |
| not in it, for `async` | 0 |
| not in it, for a value of any type | 2 |
| not in it, for something else | 0 |

- `std::alloc::Layout::extend` `(&Layout, Layout) -> (Layout, usize), or the error 'layout_error'`: a native module cannot return `(Layout, usize)`: an object cannot be one of several results
- `std::alloc::Layout::repeat` `(&Layout, usize) -> (Layout, usize), or the error 'layout_error'`: a native module cannot return `(Layout, usize)`: an object cannot be one of several results
- `std::boxed::Box::into_non_null_with_allocator` `(Box<T>) -> (NonNull<T>, std::alloc::Global)`: a native module cannot return `(NonNull<T>, std::alloc::Global)`: an object cannot be one of several results
- `std::io::IntoInnerError::into_parts` `(IntoInnerError<W>) -> (std::io::Error, W)`: a native module cannot return `(std::io::Error, W)`: an object cannot be one of several results
- `std::io::pipe` `() -> (PipeReader, PipeWriter), or an error by its kind, else 'error'`: a native module cannot return `(PipeReader, PipeWriter)`: an object cannot be one of several results
- `std::mem::drop` `(T) -> ()`: a native module cannot take `T`: it can be any value of a script, such as a table, and a native module only gets items
- `std::mem::forget` `(T) -> ()`: a native module cannot take `T`: it can be any value of a script, such as a table, and a native module only gets items
- `std::net::TcpListener::accept` `(&TcpListener) -> (TcpStream, std::net::SocketAddr), or an error by its kind, else 'error'`: a native module cannot return `(TcpStream, std::net::SocketAddr)`: an object cannot be one of several results
- `std::os::unix::net::UnixDatagram::pair` `() -> (UnixDatagram, UnixDatagram), or an error by its kind, else 'error'`: a native module cannot return `(UnixDatagram, UnixDatagram)`: an object cannot be one of several results (only on linux and macos)
- `std::os::unix::net::UnixListener::accept` `(&UnixListener) -> (UnixStream, std::os::unix::net::SocketAddr), or an error by its kind, else 'error'`: a native module cannot return `(UnixStream, std::os::unix::net::SocketAddr)`: an object cannot be one of several results (only on linux and macos)
- `std::os::unix::net::UnixStream::pair` `() -> (UnixStream, UnixStream), or an error by its kind, else 'error'`: a native module cannot return `(UnixStream, UnixStream)`: an object cannot be one of several results (only on linux and macos)
- `std::sync::mpsc::channel` `() -> (std::sync::mpsc::Sender<T>, std::sync::mpsc::Receiver<T>)`: a native module cannot return `(std::sync::mpsc::Sender<T>, std::sync::mpsc::Receiver<T>)`: an object cannot be one of several results
- `std::sync::mpsc::sync_channel` `(usize) -> (SyncSender<T>, std::sync::mpsc::Receiver<T>)`: a native module cannot return `(SyncSender<T>, std::sync::mpsc::Receiver<T>)`: an object cannot be one of several results
