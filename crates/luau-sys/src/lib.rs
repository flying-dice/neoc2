//! The functions of Luau's C API that neoc uses. `check.cpp` checks them against Luau's headers.
//!
//! Luau raises errors as C++ exceptions, so most of these can unwind.

#![allow(non_camel_case_types)]

use std::ffi::{c_char, c_int, c_uchar, c_void};

/// How to compile. What is after `coverageLevel` in C is `others` here, all of it zero.
#[repr(C)]
pub struct lua_CompileOptions {
    pub optimization_level: c_int,
    pub debug_level: c_int,
    pub type_info_level: c_int,
    pub coverage_level: c_int,
    pub others: [*const c_void; 10],
}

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
    /// `useratom`, `userfinalizer`, four for debuggers, and `onallocate`.
    unused: [Option<unsafe extern "C-unwind" fn()>; 7],
    pub preresume: Option<unsafe extern "C-unwind" fn(*mut lua_State)>,
    pub postresume: Option<unsafe extern "C-unwind" fn(*mut lua_State)>,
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

/// How `types.cpp` gets at the files of a script. Each function gets `context`, and none may unwind but `init` and those that take a VM.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct lute_ModuleFiles {
    /// Tells how to go from one module to another. `get_chunkname` is the path that the checker then knows the module by.
    pub init: luarequire_Configuration_init,
    pub context: *mut c_void,
    /// Pushes the text of the module that was found last, or nil.
    pub push_found: unsafe extern "C-unwind" fn(*mut lua_State, *mut c_void),
    /// Pushes the text of the file with this path, or nil.
    pub push_file: unsafe extern "C-unwind" fn(*mut lua_State, *mut c_void, *const c_char),
    /// Whether there is a file with this path. A link is none.
    pub is_file: unsafe extern "C-unwind" fn(*mut c_void, *const c_char) -> bool,
    /// Pushes what comes in on stdin until its end, or nil. Raises an error if the script may not have it.
    pub push_input: unsafe extern "C-unwind" fn(*mut lua_State, *mut c_void),
    /// Prepares the VM that Luau's library has made for a configuration in Luau, right before that runs. Returns the most
    /// milliseconds that it can run. Each coroutine that the configuration makes must get the thread data of the one that
    /// makes it, because `types.cpp` keeps the end of that time there.
    pub prepare_configuration: unsafe extern "C-unwind" fn(*mut lua_State, *mut c_void) -> c_int,
    /// Whether a bare name such as `pears` is `@pears`, as for [`lute_push_require_with_bare_packages`].
    pub has_bare_packages: bool,
    /// Whether `shop:pears` is `@shop/pears`, as for [`lute_push_require_with_schemes`].
    pub has_schemes: bool,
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
pub const LUA_REGISTRYINDEX: c_int = -10000;
pub const LUA_GLOBALSINDEX: c_int = -10002;
/// `lua_upvalueindex(1)`.
pub const FIRST_UPVALUE: c_int = LUA_GLOBALSINDEX - 1;
pub const LUA_MINSTACK: c_int = 20;
pub const LUA_OK: c_int = 0;
/// There is no value at this index.
pub const LUA_TNONE: c_int = -1;
pub const LUA_TNIL: c_int = 0;
pub const LUA_TBOOLEAN: c_int = 1;
pub const LUA_TLIGHTUSERDATA: c_int = 2;
pub const LUA_TNUMBER: c_int = 3;
pub const LUA_TVECTOR: c_int = 4;
pub const LUA_TSTRING: c_int = 5;
pub const LUA_TTABLE: c_int = 6;
pub const LUA_TFUNCTION: c_int = 7;
pub const LUA_TUSERDATA: c_int = 8;
pub const LUA_TTHREAD: c_int = 9;
pub const LUA_TBUFFER: c_int = 10;
pub const LUA_YIELD: c_int = 1;
pub const LUA_BREAK: c_int = 6;
pub const LUA_MULTRET: c_int = -1;
pub const LUA_CORUN: c_int = 0;
pub const LUA_COSUS: c_int = 1;
pub const LUA_CONOR: c_int = 2;
pub const LUA_COFIN: c_int = 3;
pub const LUA_COERR: c_int = 4;

/// For [`resume_other`]. `stacks.cpp` has both too.
pub const RESUME_WITH_ERROR: c_int = -1;
pub const RESUME_WITHOUT_MEMORY: c_int = -2;

mod require;
pub use require::*;

unsafe extern "C-unwind" {
    /// From `finalizers.cpp`: moves the finalizers of the coroutine `from`, which has ended, to the new coroutine `to`. Resume `to` with as many
    /// arguments as this returns, and it runs them. That is 0 if the results of `from` are too many. Then `to` raises an error when it is
    /// resumed. Nothing is left on `from`.
    ///
    /// # Safety
    /// `l` must be running a call, with room for two values. `from` must have ended, with its results on its stack, or its error on top. `to` must be new. Both must be of the same VM as `l`.
    pub fn move_finalizers(l: *mut lua_State, from: *mut lua_State, to: *mut lua_State) -> c_int;
    /// From `finalizers.cpp`: forgets what a coroutine has left for its end.
    ///
    /// # Safety
    /// It must be alive, and not be running.
    pub fn drop_finalizers(l: *mut lua_State);
    /// From `stacks.cpp`: gives `other` room for as many more values, even if it has as many as a script may have. Raises an error on `l` if there is no memory for that.
    ///
    /// # Safety
    /// `l` must be running a protected call. `other` must be alive, and of the same VM.
    pub fn make_room_on_other(l: *mut lua_State, other: *mut lua_State, size: c_int);

    /// From `stacks.cpp`: makes a coroutine that waits one that has failed. That is also possible in `interrupt`, and `lua_resetthread` has to follow later.
    ///
    /// # Safety
    /// It must be suspended, and not be freed yet.
    pub fn fail_suspended(l: *mut lua_State);
    /// From `stacks.cpp`: 1 if a collection has found that nothing reaches this coroutine, and has yet to free it. Nothing may use it then.
    ///
    /// # Safety
    /// It must not be freed yet.
    pub fn is_about_to_be_freed(l: *mut lua_State) -> c_int;

    /// From `stacks.cpp`: resumes `other` as `lua_resume` does, or as `lua_resumeerror` for [`RESUME_WITH_ERROR`]. Returns [`RESUME_WITHOUT_MEMORY`] if there is none
    /// to tell that it cannot be resumed, where those would raise an error that belongs to `other`.
    ///
    /// # Safety
    /// Both must be alive and of the same VM, and `from` must be running a call, which waits meanwhile. `other` must have as many values as `arguments` on top of its stack,
    /// or its error for [`RESUME_WITH_ERROR`]. It need not be suspended: then it does not run, and gets a text on top that says so.
    pub fn resume_other(other: *mut lua_State, from: *mut lua_State, arguments: c_int) -> c_int;

    pub fn lua_callbacks(l: *mut lua_State) -> *mut lua_Callbacks;
    pub fn lua_checkstack(l: *mut lua_State, space: c_int) -> c_int;
    pub fn lua_close(l: *mut lua_State);
    pub fn lua_concat(l: *mut lua_State, n: c_int);
    pub fn lua_costatus(l: *mut lua_State, coroutine: *mut lua_State) -> c_int;
    pub fn lua_cpcall(l: *mut lua_State, f: Option<lua_CFunction>, data: *mut c_void) -> c_int;
    pub fn lua_createtable(l: *mut lua_State, items: c_int, fields: c_int);
    pub fn lua_encodepointer(l: *mut lua_State, pointer: usize) -> usize;
    pub fn lua_error(l: *mut lua_State) -> !;
    pub fn lua_gc(l: *mut lua_State, what: c_int, data: c_int) -> c_int;
    pub fn lua_getallocf(l: *mut lua_State, data: *mut *mut c_void) -> Option<lua_Alloc>;
    pub fn lua_getfield(l: *mut lua_State, index: c_int, name: *const c_char) -> c_int;
    pub fn lua_getinfo(
        l: *mut lua_State,
        level: c_int,
        what: *const c_char,
        info: *mut lua_Debug,
    ) -> c_int;
    pub fn lua_getlightuserdataname(l: *mut lua_State, tag: c_int) -> *const c_char;
    pub fn lua_getmetatable(l: *mut lua_State, index: c_int) -> c_int;
    pub fn lua_getthreaddata(l: *mut lua_State) -> *mut c_void;
    pub fn lua_gettop(l: *mut lua_State) -> c_int;
    pub fn lua_getupvalue(l: *mut lua_State, function: c_int, number: c_int) -> *const c_char;
    pub fn lua_getuserdatametatable(l: *mut lua_State, tag: c_int);
    pub fn lua_hasfinalizers(l: *mut lua_State) -> c_int;
    pub fn lua_insert(l: *mut lua_State, index: c_int);
    pub fn lua_isthreadreset(l: *mut lua_State) -> c_int;
    pub fn lua_isyieldable(l: *mut lua_State) -> c_int;
    pub fn lua_mainthread(l: *mut lua_State) -> *mut lua_State;
    pub fn lua_lightuserdatatag(l: *mut lua_State, index: c_int) -> c_int;
    pub fn lua_next(l: *mut lua_State, table_index: c_int) -> c_int;
    pub fn lua_newbuffer(l: *mut lua_State, size: usize) -> *mut c_void;
    pub fn lua_newstate(allocate: Option<lua_Alloc>, data: *mut c_void) -> *mut lua_State;
    pub fn lua_newthread(l: *mut lua_State) -> *mut lua_State;
    pub fn lua_newuserdatatagged(l: *mut lua_State, size: usize, tag: c_int) -> *mut c_void;
    pub fn lua_newuserdatataggedwithmetatable(
        l: *mut lua_State,
        size: usize,
        tag: c_int,
    ) -> *mut c_void;
    pub fn lua_newuserdatadtor(
        l: *mut lua_State,
        size: usize,
        destructor: Option<lua_Destructor>,
    ) -> *mut c_void;
    pub fn lua_objlen(l: *mut lua_State, index: c_int) -> c_int;
    pub fn lua_pcall(l: *mut lua_State, arguments: c_int, results: c_int, handler: c_int) -> c_int;
    pub fn lua_pcallyieldable(
        l: *mut lua_State,
        arguments: c_int,
        results: c_int,
        handler: c_int,
    ) -> c_int;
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
    pub fn lua_pushthread(l: *mut lua_State) -> c_int;
    pub fn lua_pushvalue(l: *mut lua_State, index: c_int);
    pub fn lua_pushvector(l: *mut lua_State, x: f32, y: f32, z: f32);
    pub fn lua_rawcheckstack(l: *mut lua_State, size: c_int);
    pub fn lua_rawget(l: *mut lua_State, table_index: c_int) -> c_int;
    pub fn lua_rawgetfield(l: *mut lua_State, table_index: c_int, name: *const c_char) -> c_int;
    pub fn lua_rawgeti(l: *mut lua_State, table_index: c_int, key: c_int) -> c_int;
    pub fn lua_rawgetptagged(
        l: *mut lua_State,
        table_index: c_int,
        key: *mut c_void,
        tag: c_int,
    ) -> c_int;
    pub fn lua_rawiter(l: *mut lua_State, table_index: c_int, place: c_int) -> c_int;
    pub fn lua_rawset(l: *mut lua_State, table_index: c_int);
    pub fn lua_rawsetfield(l: *mut lua_State, table_index: c_int, name: *const c_char);
    pub fn lua_rawseti(l: *mut lua_State, table_index: c_int, key: c_int);
    pub fn lua_rawsetptagged(l: *mut lua_State, table_index: c_int, key: *mut c_void, tag: c_int);
    pub fn lua_ref(l: *mut lua_State, index: c_int) -> c_int;
    pub fn lua_remove(l: *mut lua_State, index: c_int);
    pub fn lua_replace(l: *mut lua_State, index: c_int);
    pub fn lua_resetthread(l: *mut lua_State);
    pub fn lua_resume(l: *mut lua_State, from: *mut lua_State, arguments: c_int) -> c_int;
    pub fn lua_setfield(l: *mut lua_State, index: c_int, name: *const c_char);
    pub fn lua_setlightuserdataname(l: *mut lua_State, tag: c_int, name: *const c_char);
    pub fn lua_setmetatable(l: *mut lua_State, index: c_int) -> c_int;
    pub fn lua_setreadonly(l: *mut lua_State, index: c_int, enabled: c_int);
    pub fn lua_setthreaddata(l: *mut lua_State, data: *mut c_void);
    pub fn lua_status(l: *mut lua_State) -> c_int;
    pub fn lua_settop(l: *mut lua_State, index: c_int);
    pub fn lua_setuserdatadtor(l: *mut lua_State, tag: c_int, destructor: Option<lua_Destructor>);
    pub fn lua_setuserdatametatable(l: *mut lua_State, tag: c_int);
    pub fn lua_stackdepth(l: *mut lua_State) -> c_int;
    pub fn lua_toboolean(l: *mut lua_State, index: c_int) -> c_int;
    pub fn lua_tobuffer(l: *mut lua_State, index: c_int, size: *mut usize) -> *mut c_void;
    pub fn lua_tocfunction(l: *mut lua_State, index: c_int) -> Option<lua_CFunction>;
    pub fn lua_tolightuserdata(l: *mut lua_State, index: c_int) -> *mut c_void;
    pub fn lua_tonumberx(l: *mut lua_State, index: c_int, is_number: *mut c_int) -> f64;
    pub fn lua_tolstring(l: *mut lua_State, index: c_int, size: *mut usize) -> *const c_char;
    pub fn lua_topointer(l: *mut lua_State, index: c_int) -> *const c_void;
    pub fn lua_tothread(l: *mut lua_State, index: c_int) -> *mut lua_State;
    pub fn lua_touserdata(l: *mut lua_State, index: c_int) -> *mut c_void;
    pub fn lua_touserdatatagged(l: *mut lua_State, index: c_int, tag: c_int) -> *mut c_void;
    pub fn lua_tovector(l: *mut lua_State, index: c_int) -> *const f32;
    pub fn lua_type(l: *mut lua_State, index: c_int) -> c_int;
    pub fn lua_unref(l: *mut lua_State, reference: c_int) -> c_int;
    pub fn lua_userdatatag(l: *mut lua_State, index: c_int) -> c_int;
    pub fn lua_xmove(from: *mut lua_State, to: *mut lua_State, values: c_int);
    pub fn lua_xpush(from: *mut lua_State, to: *mut lua_State, index: c_int);
    pub fn lua_yield(l: *mut lua_State, results: c_int) -> c_int;

    pub fn luaL_checkany(l: *mut lua_State, index: c_int);
    pub fn luaL_checkboolean(l: *mut lua_State, index: c_int) -> c_int;
    pub fn luaL_checklstring(l: *mut lua_State, index: c_int, size: *mut usize) -> *const c_char;
    pub fn luaL_checkstack(l: *mut lua_State, space: c_int, message: *const c_char);
    pub fn luaL_checknumber(l: *mut lua_State, index: c_int) -> f64;
    pub fn luaL_openlibs(l: *mut lua_State);
    pub fn luaL_sandbox(l: *mut lua_State);
    pub fn luaL_sandboxthread(l: *mut lua_State);
    pub fn luaL_tolstring(l: *mut lua_State, index: c_int, size: *mut usize) -> *const c_char;
    pub fn luaL_argerrorL(l: *mut lua_State, argument: c_int, message: *const c_char) -> !;
    pub fn luaL_typeerrorL(l: *mut lua_State, argument: c_int, expected: *const c_char) -> !;
    pub fn luaL_typename(l: *mut lua_State, index: c_int) -> *const c_char;
    pub fn luaL_where(l: *mut lua_State, level: c_int);

    pub fn luau_codegen_compile(l: *mut lua_State, index: c_int);
    pub fn luau_codegen_create(l: *mut lua_State);
    pub fn luau_codegen_supported() -> c_int;
    pub fn luau_compile(
        source: *const c_char,
        size: usize,
        options: *mut lua_CompileOptions,
        bytecode_size: *mut usize,
    ) -> *mut c_char;
    pub fn luau_load(
        l: *mut lua_State,
        name: *const c_char,
        bytecode: *const c_char,
        size: usize,
        environment: c_int,
    ) -> c_int;

    // From `syntax.cpp`, `compile.cpp` and `resolve.cpp`, and named after the functions of Lute that they are like. Unlike `luau_compile` and
    // `luau_load`, these are for scripts to call, and check what a script passes. Those with only `l` can be
    // given to a script directly, but the host has to remember the names that scripts give to `lute_load`, see `luau.rs` of `luau-vm`. The others need
    // a Rust function that passes the rest.
    pub fn lute_compile(l: *mut lua_State, memory: lute_NativeMemory) -> c_int;
    /// Why a `.config.luau` with this source must not run, although Luau would run it, or null. The text is there for ever.
    pub fn lute_configuration_problem(source: *const c_char, size: usize) -> *const c_char;
    pub fn lute_create_span(l: *mut lua_State) -> c_int;
    pub fn lute_load(l: *mut lua_State) -> c_int;
    pub fn lute_parse(l: *mut lua_State, memory: lute_NativeMemory) -> c_int;
    pub fn lute_parse_expression(l: *mut lua_State, memory: lute_NativeMemory) -> c_int;
    /// Pushes a `require` like that of `luarequire_pushrequire`, which also takes a bare name such as `pears` for
    /// `@pears`. The same rules hold for its arguments.
    pub fn lute_push_require_with_bare_packages(
        l: *mut lua_State,
        init: luarequire_Configuration_init,
        context: *mut c_void,
    ) -> c_int;
    /// As [`lute_push_require_with_bare_packages`], but takes `shop:pears` for `@shop/pears`, and no bare name.
    pub fn lute_push_require_with_schemes(
        l: *mut lua_State,
        init: luarequire_Configuration_init,
        context: *mut c_void,
    ) -> c_int;
    pub fn lute_resolve_module(
        l: *mut lua_State,
        init: luarequire_Configuration_init,
        context: *mut c_void,
        has_bare_packages: bool,
        has_schemes: bool,
    ) -> c_int;

    /// From `vm_memory_limit.cpp`. Lets a VM that `luaL_newstate` has made take no more bytes than this from now on, and
    /// uses its `userdata` for that.
    pub fn limit_vm_memory(l: *mut lua_State, limit: usize);

    /// From `types.cpp`, for a script to call with the path of a module. The time is what the script has left, or infinity.
    pub fn lute_type_of_module(
        l: *mut lua_State,
        files: lute_ModuleFiles,
        memory: lute_NativeMemory,
        seconds: f64,
    ) -> c_int;
}

unsafe extern "C" {
    /// From `global_requires.cpp`: writes 1 to `marks` at each byte where the global `require` begins. Returns null, or what is wrong, as a text that
    /// is there for ever.
    ///
    /// # Safety
    /// `source` must have `size` bytes, and `marks` as many that can be written.
    pub fn find_global_requires(
        source: *const c_char,
        size: usize,
        marks: *mut c_uchar,
    ) -> *const c_char;
    /// From `stdout.cpp`: writes out what C still holds of what Luau printed.
    pub fn flush_stdout();
    /// From C, for what `luau_compile` and `realloc` return.
    pub fn free(memory: *mut c_void);
    pub fn realloc(memory: *mut c_void, size: usize) -> *mut c_void;
}
