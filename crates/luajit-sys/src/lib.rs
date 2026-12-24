//! OpenResty's LuaJIT behind the functions that `luau-sys` declares, so that `luau-vm` runs on either.
//!
//! For a trial. What LuaJIT has no function for, `shim.c` imitates as `nc_NAME`, or leaves out, and says so there.
//! LuaJIT raises errors with the system's unwinder, so most of these can unwind.

#![allow(non_camel_case_types)]

use std::ffi::{c_char, c_int, c_void};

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

pub const LUA_GLOBALSINDEX: c_int = -10002;
/// `lua_upvalueindex(1)`.
pub const FIRST_UPVALUE: c_int = LUA_GLOBALSINDEX - 1;
pub const LUA_MINSTACK: c_int = 20;
pub const LUA_OK: c_int = 0;
pub const LUA_TNUMBER: c_int = 3;
pub const LUA_TSTRING: c_int = 4;

unsafe extern "C-unwind" {
    pub fn lua_close(l: *mut lua_State);
    pub fn lua_concat(l: *mut lua_State, n: c_int);
    pub fn lua_cpcall(l: *mut lua_State, f: Option<lua_CFunction>, data: *mut c_void) -> c_int;
    pub fn lua_createtable(l: *mut lua_State, items: c_int, fields: c_int);
    pub fn lua_error(l: *mut lua_State) -> !;
    #[link_name = "nc_lua_getlightuserdataname"]
    pub fn lua_getlightuserdataname(l: *mut lua_State, tag: c_int) -> *const c_char;
    #[link_name = "nc_lua_lightuserdatatag"]
    pub fn lua_lightuserdatatag(l: *mut lua_State, index: c_int) -> c_int;
    pub fn lua_newstate(allocate: Option<lua_Alloc>, data: *mut c_void) -> *mut lua_State;
    pub fn lua_newthread(l: *mut lua_State) -> *mut lua_State;
    pub fn lua_pcall(l: *mut lua_State, arguments: c_int, results: c_int, handler: c_int) -> c_int;
    pub fn lua_pushboolean(l: *mut lua_State, boolean: c_int);
    #[link_name = "nc_lua_pushcclosurek"]
    pub fn lua_pushcclosurek(
        l: *mut lua_State,
        f: Option<lua_CFunction>,
        name: *const c_char,
        upvalues: c_int,
        continuation: Option<lua_Continuation>,
    );
    #[link_name = "nc_lua_pushlightuserdatatagged"]
    pub fn lua_pushlightuserdatatagged(l: *mut lua_State, value: *mut c_void, tag: c_int);
    pub fn lua_pushlstring(l: *mut lua_State, text: *const c_char, size: usize);
    pub fn lua_pushnumber(l: *mut lua_State, number: f64);
    pub fn lua_pushstring(l: *mut lua_State, text: *const c_char);
    pub fn lua_pushvalue(l: *mut lua_State, index: c_int);
    pub fn lua_setfield(l: *mut lua_State, index: c_int, name: *const c_char);
    #[link_name = "nc_lua_setlightuserdataname"]
    pub fn lua_setlightuserdataname(l: *mut lua_State, tag: c_int, name: *const c_char);
    #[link_name = "nc_lua_setmetatable"]
    pub fn lua_setmetatable(l: *mut lua_State, index: c_int) -> c_int;
    #[link_name = "nc_lua_setreadonly"]
    pub fn lua_setreadonly(l: *mut lua_State, index: c_int, enabled: c_int);
    pub fn lua_settop(l: *mut lua_State, index: c_int);
    #[link_name = "nc_lua_tolightuserdata"]
    pub fn lua_tolightuserdata(l: *mut lua_State, index: c_int) -> *mut c_void;
    pub fn lua_tolstring(l: *mut lua_State, index: c_int, size: *mut usize) -> *const c_char;
    pub fn lua_touserdata(l: *mut lua_State, index: c_int) -> *mut c_void;
    pub fn lua_type(l: *mut lua_State, index: c_int) -> c_int;

    #[link_name = "nc_luaL_checklstring"]
    pub fn luaL_checklstring(l: *mut lua_State, index: c_int, size: *mut usize) -> *const c_char;
    #[link_name = "nc_luaL_checknumber"]
    pub fn luaL_checknumber(l: *mut lua_State, index: c_int) -> f64;
    pub fn luaL_newstate() -> *mut lua_State;
    #[link_name = "nc_luaL_openlibs"]
    pub fn luaL_openlibs(l: *mut lua_State);
    #[link_name = "nc_luaL_sandbox"]
    pub fn luaL_sandbox(l: *mut lua_State);
    #[link_name = "nc_luaL_sandboxthread"]
    pub fn luaL_sandboxthread(l: *mut lua_State);
    #[link_name = "nc_luaL_tolstring"]
    pub fn luaL_tolstring(l: *mut lua_State, index: c_int, size: *mut usize) -> *const c_char;
    #[link_name = "nc_luaL_typeerrorL"]
    pub fn luaL_typeerrorL(l: *mut lua_State, argument: c_int, expected: *const c_char) -> !;
    #[link_name = "nc_luaL_typename"]
    pub fn luaL_typename(l: *mut lua_State, index: c_int) -> *const c_char;
    pub fn luaL_where(l: *mut lua_State, level: c_int);

    #[link_name = "nc_luau_compile"]
    pub fn luau_compile(
        source: *const c_char,
        size: usize,
        options: *mut c_void,
        bytecode_size: *mut usize,
    ) -> *mut c_char;
    #[link_name = "nc_luau_load"]
    pub fn luau_load(
        l: *mut lua_State,
        name: *const c_char,
        bytecode: *const c_char,
        size: usize,
        environment: c_int,
    ) -> c_int;
}

unsafe extern "C" {
    /// From `shim.c`: writes out what C still holds of what LuaJIT printed.
    pub fn flush_stdout();
    /// From C, for what `luau_compile` returns.
    pub fn free(memory: *mut c_void);
}
