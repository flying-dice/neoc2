//! The functions of Luau's C API that neoc uses. `check.cpp` checks them against Luau's headers.
//!
//! Luau raises errors as C++ exceptions, so most of these can unwind.

#![allow(non_camel_case_types)]

use std::ffi::{c_char, c_int, c_uchar, c_void};

#[repr(C)]
pub struct lua_State {
    _opaque: [u8; 0],
}

pub type lua_Alloc = unsafe extern "C-unwind" fn(
    data: *mut c_void,
    memory: *mut c_void,
    old_size: usize,
    new_size: usize,
) -> *mut c_void;
pub type lua_CFunction = unsafe extern "C-unwind" fn(*mut lua_State) -> c_int;
pub type lua_Continuation = unsafe extern "C-unwind" fn(*mut lua_State, c_int) -> c_int;
pub type lua_Destructor = unsafe extern "C-unwind" fn(*mut lua_State, *mut c_void);

/// Only the first fields. Luau makes it, and has more behind them.
#[repr(C)]
pub struct lua_Callbacks {
    pub userdata: *mut c_void,
    pub interrupt: Option<unsafe extern "C-unwind" fn(*mut lua_State, c_int)>,
    pub panic: Option<unsafe extern "C-unwind" fn(*mut lua_State, c_int)>,
    pub userthread: Option<unsafe extern "C-unwind" fn(*mut lua_State, *mut lua_State)>,
}

pub const LUA_IDSIZE: usize = 256;

#[repr(C)]
pub struct lua_Debug {
    pub name: *const c_char,
    pub what: *const c_char,
    pub source: *const c_char,
    pub short_src: *const c_char,
    pub linedefined: c_int,
    pub currentline: c_int,
    pub protoid: c_int,
    pub bytecodeid: c_int,
    pub nupvals: c_uchar,
    pub nparams: c_uchar,
    pub isvararg: c_char,
    pub userdata: *mut c_void,
    pub ssbuf: [c_char; LUA_IDSIZE],
}

/// How the type checker of `types.cpp` gets at files. It calls the first three as Luau calls the functions of a script. So they
/// check their arguments, and may raise an error. The last must not.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct lute_ModuleFiles {
    /// Takes the path of a file, and returns its text, or nil.
    pub read: lua_CFunction,
    /// Takes what a script requires, and the name of the script with an `@` in front, and returns the path, or nil for a module that is no file.
    pub resolve: lua_CFunction,
    /// Takes the path of a module, and returns the configurations of the folders around it as a list, from the outermost to the closest: the text
    /// of each, and then whether it is written in Luau.
    pub configurations: lua_CFunction,
    /// Prepares the VM that Luau's library has made for a configuration in Luau, right before that runs. Returns the most
    /// milliseconds that it can run. Each coroutine that the configuration makes must get the thread data of the one that
    /// makes it, because `types.cpp` keeps the end of that time there.
    pub prepare_configuration: unsafe extern "C-unwind" fn(*mut lua_State) -> c_int,
}

/// How the host counts what Luau's own tools take for a script. Neither function may unwind, or call anything in C++
/// that uses `operator new`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct lute_NativeMemory {
    /// False if there cannot be as much more.
    pub take: unsafe extern "C" fn(*mut lua_State, size: usize) -> bool,
    pub give_back: unsafe extern "C" fn(*mut lua_State, size: usize),
}

pub const LUA_GCRESTART: c_int = 1;
pub const LUA_GCCOLLECT: c_int = 2;
pub const LUA_GCCOUNT: c_int = 3;
pub const LUA_GCSTEP: c_int = 6;
pub const LUA_GLOBALSINDEX: c_int = -10002;
/// `lua_upvalueindex(1)`.
pub const FIRST_UPVALUE: c_int = LUA_GLOBALSINDEX - 1;
pub const LUA_MINSTACK: c_int = 20;
pub const LUA_OK: c_int = 0;
pub const LUA_REGISTRYINDEX: c_int = -10000;
/// There is no value at this index.
pub const LUA_TNONE: c_int = -1;
pub const LUA_TNIL: c_int = 0;
pub const LUA_TBOOLEAN: c_int = 1;
pub const LUA_TNUMBER: c_int = 3;
pub const LUA_TSTRING: c_int = 5;
pub const LUA_TTABLE: c_int = 6;
pub const LUA_TFUNCTION: c_int = 7;
pub const LUA_YIELD: c_int = 1;
pub const LUA_CONOR: c_int = 2;

mod require;
pub use require::*;

unsafe extern "C-unwind" {
    pub fn lua_callbacks(l: *mut lua_State) -> *mut lua_Callbacks;
    pub fn lua_call(l: *mut lua_State, arguments: c_int, results: c_int);
    pub fn lua_close(l: *mut lua_State);
    pub fn lua_concat(l: *mut lua_State, n: c_int);
    pub fn lua_costatus(l: *mut lua_State, coroutine: *mut lua_State) -> c_int;
    pub fn lua_cpcall(l: *mut lua_State, f: Option<lua_CFunction>, data: *mut c_void) -> c_int;
    pub fn lua_createtable(l: *mut lua_State, items: c_int, fields: c_int);
    pub fn lua_error(l: *mut lua_State) -> !;
    pub fn lua_gc(l: *mut lua_State, what: c_int, data: c_int) -> c_int;
    pub fn lua_getallocf(l: *mut lua_State, data: *mut *mut c_void) -> Option<lua_Alloc>;
    pub fn lua_getinfo(
        l: *mut lua_State,
        level: c_int,
        what: *const c_char,
        info: *mut lua_Debug,
    ) -> c_int;
    pub fn lua_getfield(l: *mut lua_State, index: c_int, name: *const c_char) -> c_int;
    pub fn lua_getlightuserdataname(l: *mut lua_State, tag: c_int) -> *const c_char;
    pub fn lua_getthreaddata(l: *mut lua_State) -> *mut c_void;
    pub fn lua_gettop(l: *mut lua_State) -> c_int;
    pub fn lua_mainthread(l: *mut lua_State) -> *mut lua_State;
    pub fn lua_lightuserdatatag(l: *mut lua_State, index: c_int) -> c_int;
    pub fn lua_newstate(allocate: Option<lua_Alloc>, data: *mut c_void) -> *mut lua_State;
    pub fn lua_newthread(l: *mut lua_State) -> *mut lua_State;
    pub fn lua_newuserdatatagged(l: *mut lua_State, size: usize, tag: c_int) -> *mut c_void;
    pub fn lua_objlen(l: *mut lua_State, index: c_int) -> c_int;
    pub fn lua_pcall(l: *mut lua_State, arguments: c_int, results: c_int, handler: c_int) -> c_int;
    pub fn lua_pushboolean(l: *mut lua_State, boolean: c_int);
    pub fn lua_pushcclosurek(
        l: *mut lua_State,
        f: Option<lua_CFunction>,
        name: *const c_char,
        upvalues: c_int,
        continuation: Option<lua_Continuation>,
    );
    pub fn lua_pushlightuserdatatagged(l: *mut lua_State, value: *mut c_void, tag: c_int);
    pub fn lua_pushlstring(l: *mut lua_State, text: *const c_char, size: usize);
    pub fn lua_pushnil(l: *mut lua_State);
    pub fn lua_pushnumber(l: *mut lua_State, number: f64);
    pub fn lua_pushstring(l: *mut lua_State, text: *const c_char);
    pub fn lua_pushvalue(l: *mut lua_State, index: c_int);
    pub fn lua_rawcheckstack(l: *mut lua_State, size: c_int);
    pub fn lua_rawgetfield(l: *mut lua_State, table_index: c_int, name: *const c_char) -> c_int;
    pub fn lua_rawgeti(l: *mut lua_State, table_index: c_int, key: c_int) -> c_int;
    pub fn lua_rawgetptagged(
        l: *mut lua_State,
        table_index: c_int,
        key: *mut c_void,
        tag: c_int,
    ) -> c_int;
    pub fn lua_rawseti(l: *mut lua_State, table_index: c_int, key: c_int);
    pub fn lua_rawsetptagged(l: *mut lua_State, table_index: c_int, key: *mut c_void, tag: c_int);
    pub fn lua_remove(l: *mut lua_State, index: c_int);
    pub fn lua_resume(l: *mut lua_State, from: *mut lua_State, arguments: c_int) -> c_int;
    pub fn lua_setfield(l: *mut lua_State, index: c_int, name: *const c_char);
    pub fn lua_setlightuserdataname(l: *mut lua_State, tag: c_int, name: *const c_char);
    pub fn lua_setmetatable(l: *mut lua_State, index: c_int) -> c_int;
    pub fn lua_setreadonly(l: *mut lua_State, index: c_int, enabled: c_int);
    pub fn lua_setthreaddata(l: *mut lua_State, data: *mut c_void);
    pub fn lua_settop(l: *mut lua_State, index: c_int);
    pub fn lua_setuserdatadtor(l: *mut lua_State, tag: c_int, destructor: Option<lua_Destructor>);
    pub fn lua_tolightuserdata(l: *mut lua_State, index: c_int) -> *mut c_void;
    pub fn lua_tolstring(l: *mut lua_State, index: c_int, size: *mut usize) -> *const c_char;
    pub fn lua_tothread(l: *mut lua_State, index: c_int) -> *mut lua_State;
    pub fn lua_touserdata(l: *mut lua_State, index: c_int) -> *mut c_void;
    pub fn lua_touserdatatagged(l: *mut lua_State, index: c_int, tag: c_int) -> *mut c_void;
    pub fn lua_type(l: *mut lua_State, index: c_int) -> c_int;
    pub fn lua_xmove(from: *mut lua_State, to: *mut lua_State, values: c_int);

    pub fn luaL_checkboolean(l: *mut lua_State, index: c_int) -> c_int;
    pub fn luaL_checklstring(l: *mut lua_State, index: c_int, size: *mut usize) -> *const c_char;
    pub fn luaL_checkstack(l: *mut lua_State, space: c_int, message: *const c_char);
    pub fn luaL_checknumber(l: *mut lua_State, index: c_int) -> f64;
    pub fn luaL_openlibs(l: *mut lua_State);
    pub fn luaL_sandbox(l: *mut lua_State);
    pub fn luaL_sandboxthread(l: *mut lua_State);
    pub fn luaL_tolstring(l: *mut lua_State, index: c_int, size: *mut usize) -> *const c_char;
    pub fn luaL_typeerrorL(l: *mut lua_State, argument: c_int, expected: *const c_char) -> !;
    pub fn luaL_typename(l: *mut lua_State, index: c_int) -> *const c_char;
    pub fn luaL_where(l: *mut lua_State, level: c_int);

    pub fn luau_codegen_compile(l: *mut lua_State, index: c_int);
    pub fn luau_codegen_create(l: *mut lua_State);
    pub fn luau_codegen_supported() -> c_int;
    pub fn luau_compile(
        source: *const c_char,
        size: usize,
        options: *mut c_void,
        bytecode_size: *mut usize,
    ) -> *mut c_char;
    pub fn luau_load(
        l: *mut lua_State,
        name: *const c_char,
        bytecode: *const c_char,
        size: usize,
        environment: c_int,
    ) -> c_int;

    // From `syntax.cpp` and `compile.cpp`, and named after the functions of Lute that they are like. Unlike `luau_compile` and `luau_load`, these are
    // for scripts to call, and check their arguments.
    pub fn lute_compile(l: *mut lua_State, memory: lute_NativeMemory) -> c_int;
    pub fn lute_create_span(l: *mut lua_State) -> c_int;
    pub fn lute_load(l: *mut lua_State) -> c_int;
    pub fn lute_parse(l: *mut lua_State, memory: lute_NativeMemory) -> c_int;
    pub fn lute_parse_expression(l: *mut lua_State, memory: lute_NativeMemory) -> c_int;

    /// From `vm_memory_limit.cpp`. Lets a VM that `luaL_newstate` has made take no more bytes than this from now on, and
    /// uses its `userdata` for that.
    pub fn limit_vm_memory(l: *mut lua_State, limit: usize);

    /// From `types.cpp`, for a script to call with the path of a module.
    pub fn lute_type_of_module(
        l: *mut lua_State,
        files: lute_ModuleFiles,
        memory: lute_NativeMemory,
    ) -> c_int;
}

unsafe extern "C" {
    /// From `stdout.cpp`: writes out what C still holds of what Luau printed.
    pub fn flush_stdout();
    /// From C, for what `luau_compile` and `realloc` return.
    pub fn free(memory: *mut c_void);
    pub fn realloc(memory: *mut c_void, size: usize) -> *mut c_void;
}
