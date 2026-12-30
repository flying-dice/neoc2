## Signatures that a native module of `std` does not have

| signatures | count |
|---|---|
| of the bindings | 1906 |
| of the native module | 1904 |
| not in it, for what it cannot do with objects | 0 |
| not in it, for several results | 0 |
| not in it, for `async` | 0 |
| not in it, for a value of any type | 2 |
| not in it, for something else | 0 |

- `std::mem::drop` `(T) -> ()`: a native module cannot take `T`: it can be any value of a script, such as a table, and a native module only gets items
- `std::mem::forget` `(T) -> ()`: a native module cannot take `T`: it can be any value of a script, such as a table, and a native module only gets items
