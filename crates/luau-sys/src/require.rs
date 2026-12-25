//! Luau's library for `require`, from `Require.h`. It knows the rules for paths and aliases, and asks
//! the program that embeds it where the files are.

use std::ffi::{c_char, c_int, c_void};

use crate::lua_State;

pub type NavigateResult = c_int;
pub const NAVIGATE_SUCCESS: NavigateResult = 0;
pub const NAVIGATE_AMBIGUOUS: NavigateResult = 1;
pub const NAVIGATE_NOT_FOUND: NavigateResult = 2;

pub type WriteResult = c_int;
pub const WRITE_SUCCESS: WriteResult = 0;
pub const WRITE_BUFFER_TOO_SMALL: WriteResult = 1;
pub const WRITE_FAILURE: WriteResult = 2;

pub type ConfigStatus = c_int;
pub const CONFIG_ABSENT: ConfigStatus = 0;
pub const CONFIG_AMBIGUOUS: ConfigStatus = 1;
pub const CONFIG_PRESENT_JSON: ConfigStatus = 2;
pub const CONFIG_PRESENT_LUAU: ConfigStatus = 3;

pub type Ask<R> = unsafe extern "C-unwind" fn(*mut lua_State, *mut c_void) -> R;
pub type AskAbout<R> = unsafe extern "C-unwind" fn(*mut lua_State, *mut c_void, *const c_char) -> R;
pub type Write = unsafe extern "C-unwind" fn(
    *mut lua_State,
    *mut c_void,
    buffer: *mut c_char,
    buffer_size: usize,
    size: *mut usize,
) -> WriteResult;
pub type WriteAbout = unsafe extern "C-unwind" fn(
    *mut lua_State,
    *mut c_void,
    *const c_char,
    buffer: *mut c_char,
    buffer_size: usize,
    size: *mut usize,
) -> WriteResult;
pub type Load = unsafe extern "C-unwind" fn(
    *mut lua_State,
    *mut c_void,
    path: *const c_char,
    chunk_name: *const c_char,
    load_name: *const c_char,
) -> c_int;

#[repr(C)]
pub struct luarequire_Configuration {
    pub is_require_allowed: Option<AskAbout<bool>>,
    pub reset: Option<AskAbout<NavigateResult>>,
    pub jump_to_alias: Option<AskAbout<NavigateResult>>,
    pub to_alias_override: Option<AskAbout<NavigateResult>>,
    pub to_alias_fallback: Option<AskAbout<NavigateResult>>,
    pub to_parent: Option<Ask<NavigateResult>>,
    pub to_child: Option<AskAbout<NavigateResult>>,
    pub is_module_present: Option<Ask<bool>>,
    pub get_chunkname: Option<Write>,
    pub get_loadname: Option<Write>,
    pub get_cache_key: Option<Write>,
    pub get_config_status: Option<Ask<ConfigStatus>>,
    pub get_alias: Option<WriteAbout>,
    pub get_config: Option<Write>,
    pub get_luau_config_timeout: Option<Ask<c_int>>,
    pub load: Option<Load>,
}

pub type luarequire_Configuration_init = unsafe extern "C-unwind" fn(*mut luarequire_Configuration);

unsafe extern "C-unwind" {
    pub fn luarequire_clearcache(l: *mut lua_State) -> c_int;
    pub fn luarequire_pushproxyrequire(
        l: *mut lua_State,
        init: luarequire_Configuration_init,
        context: *mut c_void,
    ) -> c_int;
    pub fn luarequire_pushrequire(
        l: *mut lua_State,
        init: luarequire_Configuration_init,
        context: *mut c_void,
    ) -> c_int;
}
