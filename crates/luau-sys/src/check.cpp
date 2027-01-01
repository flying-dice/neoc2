// Stops the build when Luau's headers no longer say what lib.rs says. Keep the two in the same order.

#include <stddef.h>
#include <stdlib.h>

#include <type_traits>

#include "lua.h"
#include "luacode.h"
#include "luacodegen.h"
#include "lualib.h"

#include "Luau/Require.h"

#include "lute.h"
#include "native_memory.h"

#define CHECK(function, ...) static_assert(std::is_same_v<decltype(&function), __VA_ARGS__>, #function " has changed")

static_assert(std::is_same_v<lua_Alloc, void* (*)(void*, void*, size_t, size_t)>);
static_assert(std::is_same_v<lua_CFunction, int (*)(lua_State*)>);
static_assert(std::is_same_v<lua_Continuation, int (*)(lua_State*, int)>);
static_assert(std::is_same_v<lua_Destructor, void (*)(lua_State*, void*)>);
static_assert(sizeof(size_t) == sizeof(void*)); // Rust's usize

#define CHECK_FIELD(type, place, field, ...) \
    static_assert(offsetof(type, field) == place * sizeof(void*), #field " has moved"); \
    static_assert(std::is_same_v<decltype(type::field), __VA_ARGS__>, #field " has changed")

CHECK_FIELD(lua_Callbacks, 0, userdata, void*);
static_assert(sizeof(AtomicInterrupt) == sizeof(void*));
static_assert(std::is_trivially_default_constructible_v<AtomicInterrupt>);
CHECK_FIELD(lua_Callbacks, 1, interrupt, AtomicInterrupt);
CHECK_FIELD(lua_Callbacks, 2, panic, void (*)(lua_State*, int));
CHECK_FIELD(lua_Callbacks, 3, userthread, void (*)(lua_State*, lua_State*));

static_assert(offsetof(lua_CompileOptions, optimizationLevel) == 0);
static_assert(offsetof(lua_CompileOptions, debugLevel) == sizeof(int));
static_assert(offsetof(lua_CompileOptions, typeInfoLevel) == 2 * sizeof(int));
static_assert(offsetof(lua_CompileOptions, coverageLevel) == 3 * sizeof(int));
static_assert(offsetof(lua_CompileOptions, vectorLib) == 4 * sizeof(int));
static_assert(sizeof(lua_CompileOptions) == 4 * sizeof(int) + 10 * sizeof(void*));

CHECK_FIELD(lua_Debug, 3, short_src, const char*);
static_assert(offsetof(lua_Debug, currentline) == 4 * sizeof(void*) + sizeof(int));
static_assert(offsetof(lua_Debug, userdata) == 4 * sizeof(void*) + 4 * sizeof(int) + sizeof(void*)); // after 3 `char`
static_assert(sizeof(lua_Debug) == offsetof(lua_Debug, ssbuf) + 256 && LUA_IDSIZE == 256);
static_assert(offsetof(lua_Debug, ssbuf) == offsetof(lua_Debug, userdata) + sizeof(void*));

CHECK_FIELD(lute_ModuleFiles, 0, init, luarequire_Configuration_init);
CHECK_FIELD(lute_ModuleFiles, 1, context, void*);
CHECK_FIELD(lute_ModuleFiles, 2, push_found, void (*)(lua_State*, void*));
CHECK_FIELD(lute_ModuleFiles, 3, push_file, void (*)(lua_State*, void*, const char*));
CHECK_FIELD(lute_ModuleFiles, 4, is_file, bool (*)(void*, const char*));
CHECK_FIELD(lute_ModuleFiles, 5, push_input, void (*)(lua_State*, void*));
CHECK_FIELD(lute_ModuleFiles, 6, prepare_configuration, int (*)(lua_State*, void*));
CHECK_FIELD(lute_ModuleFiles, 7, has_bare_packages, bool);
static_assert(offsetof(lute_ModuleFiles, has_schemes) == 7 * sizeof(void*) + sizeof(bool));
static_assert(std::is_same_v<decltype(lute_ModuleFiles::has_schemes), bool>);
static_assert(sizeof(lute_ModuleFiles) == 8 * sizeof(void*));

CHECK_FIELD(lute_NativeMemory, 0, take, bool (*)(lua_State*, size_t));
CHECK_FIELD(lute_NativeMemory, 1, give_back, void (*)(lua_State*, size_t));
static_assert(sizeof(lute_NativeMemory) == 2 * sizeof(void*));

static_assert(LUA_GCRESTART == 1);
static_assert(LUA_GCCOLLECT == 2);
static_assert(LUA_GCCOUNT == 3);
static_assert(LUA_GCSTEP == 6);
static_assert(LUA_REGISTRYINDEX == -10000);
static_assert(LUA_GLOBALSINDEX == -10002);
static_assert(lua_upvalueindex(1) == LUA_GLOBALSINDEX - 1); // FIRST_UPVALUE
static_assert(LUA_MINSTACK == 20);
static_assert(LUA_OK == 0);
static_assert(LUA_TNONE == -1);
static_assert(LUA_TNIL == 0);
static_assert(LUA_TBOOLEAN == 1);
static_assert(LUA_TLIGHTUSERDATA == 2);
static_assert(LUA_TNUMBER == 3);
static_assert(LUA_TVECTOR == 4);
static_assert(LUA_VECTOR_SIZE == 3);
static_assert(LUA_TSTRING == 5);
static_assert(LUA_TTABLE == 6);
static_assert(LUA_TFUNCTION == 7);
static_assert(LUA_TUSERDATA == 8);
static_assert(LUA_TTHREAD == 9);
static_assert(LUA_TBUFFER == 10);
static_assert(LUA_YIELD == 1);
static_assert(LUA_BREAK == 6);
static_assert(LUA_MULTRET == -1);
static_assert(LUA_CORUN == 0);
static_assert(LUA_COSUS == 1);
static_assert(LUA_CONOR == 2);
static_assert(LUA_COFIN == 3);
static_assert(LUA_COERR == 4);

CHECK(lua_callbacks, lua_Callbacks* (*)(lua_State*));
CHECK(lua_checkstack, int (*)(lua_State*, int));
CHECK(lua_close, void (*)(lua_State*));
CHECK(lua_concat, void (*)(lua_State*, int));
CHECK(lua_costatus, int (*)(lua_State*, lua_State*));
CHECK(lua_cpcall, int (*)(lua_State*, lua_CFunction, void*));
CHECK(lua_createtable, void (*)(lua_State*, int, int));
CHECK(lua_encodepointer, uintptr_t (*)(lua_State*, uintptr_t));
CHECK(lua_gc, int (*)(lua_State*, int, int));
CHECK(lua_getallocf, lua_Alloc (*)(lua_State*, void**));
CHECK(lua_getfield, int (*)(lua_State*, int, const char*));
CHECK(lua_getinfo, int (*)(lua_State*, int, const char*, lua_Debug*));
CHECK(lua_getlightuserdataname, const char* (*)(lua_State*, int));
CHECK(lua_getmetatable, int (*)(lua_State*, int));
CHECK(lua_getthreaddata, void* (*)(lua_State*));
CHECK(lua_gettop, int (*)(lua_State*));
CHECK(lua_getupvalue, const char* (*)(lua_State*, int, int));
CHECK(lua_getuserdatametatable, void (*)(lua_State*, int));
CHECK(lua_hasfinalizers, int (*)(lua_State*));
CHECK(lua_insert, void (*)(lua_State*, int));
CHECK(lua_isthreadreset, int (*)(lua_State*));
CHECK(lua_isyieldable, int (*)(lua_State*));
CHECK(lua_mainthread, lua_State* (*)(lua_State*));
CHECK(lua_lightuserdatatag, int (*)(lua_State*, int));
CHECK(lua_newbuffer, void* (*)(lua_State*, size_t));
CHECK(lua_newstate, lua_State* (*)(lua_Alloc, void*));
CHECK(lua_newthread, lua_State* (*)(lua_State*));
CHECK(lua_newuserdatatagged, void* (*)(lua_State*, size_t, int));
CHECK(lua_newuserdatataggedwithmetatable, void* (*)(lua_State*, size_t, int));
CHECK(lua_newuserdatadtor, void* (*)(lua_State*, size_t, lua_Destructor));
CHECK(lua_next, int (*)(lua_State*, int));
CHECK(lua_objlen, int (*)(lua_State*, int));
CHECK(lua_pcall, int (*)(lua_State*, int, int, int));
CHECK(lua_pcallyieldable, int (*)(lua_State*, int, int, int));
CHECK(lua_pushboolean, void (*)(lua_State*, int));
CHECK(lua_pushcclosurek, void (*)(lua_State*, lua_CFunction, const char*, int, lua_Continuation));
CHECK(lua_pushlightuserdatatagged, void (*)(lua_State*, void*, int));
CHECK(lua_pushlstring, void (*)(lua_State*, const char*, size_t));
CHECK(lua_pushnil, void (*)(lua_State*));
CHECK(lua_pushnumber, void (*)(lua_State*, double));
CHECK(lua_pushstring, void (*)(lua_State*, const char*));
CHECK(lua_pushthread, int (*)(lua_State*));
CHECK(lua_pushvalue, void (*)(lua_State*, int));
CHECK(lua_pushvector, void (*)(lua_State*, float, float, float));
CHECK(lua_rawcheckstack, void (*)(lua_State*, int));
CHECK(lua_rawget, int (*)(lua_State*, int));
CHECK(lua_rawgetfield, int (*)(lua_State*, int, const char*));
CHECK(lua_rawgeti, int (*)(lua_State*, int, int));
CHECK(lua_rawgetptagged, int (*)(lua_State*, int, void*, int));
CHECK(lua_rawiter, int (*)(lua_State*, int, int));
CHECK(lua_rawset, void (*)(lua_State*, int));
CHECK(lua_rawsetfield, void (*)(lua_State*, int, const char*));
CHECK(lua_rawseti, void (*)(lua_State*, int, int));
CHECK(lua_rawsetptagged, void (*)(lua_State*, int, void*, int));
CHECK(lua_ref, int (*)(lua_State*, int));
CHECK(lua_remove, void (*)(lua_State*, int));
CHECK(lua_replace, void (*)(lua_State*, int));
CHECK(lua_resetthread, void (*)(lua_State*));
CHECK(lua_resume, int (*)(lua_State*, lua_State*, int));
CHECK(lua_setfield, void (*)(lua_State*, int, const char*));
CHECK(lua_setlightuserdataname, void (*)(lua_State*, int, const char*));
CHECK(lua_setmetatable, int (*)(lua_State*, int));
CHECK(lua_setreadonly, void (*)(lua_State*, int, int));
CHECK(lua_setthreaddata, void (*)(lua_State*, void*));
CHECK(lua_settop, void (*)(lua_State*, int));
CHECK(lua_setuserdatadtor, void (*)(lua_State*, int, lua_Destructor));
CHECK(lua_setuserdatametatable, void (*)(lua_State*, int));
CHECK(lua_stackdepth, int (*)(lua_State*));
CHECK(lua_toboolean, int (*)(lua_State*, int));
CHECK(lua_tobuffer, void* (*)(lua_State*, int, size_t*));
CHECK(lua_tocfunction, lua_CFunction (*)(lua_State*, int));
CHECK(lua_tolightuserdata, void* (*)(lua_State*, int));
CHECK(lua_tolstring, const char* (*)(lua_State*, int, size_t*));
CHECK(lua_tonumberx, double (*)(lua_State*, int, int*));
CHECK(lua_topointer, const void* (*)(lua_State*, int));
CHECK(lua_tothread, lua_State* (*)(lua_State*, int));
CHECK(lua_touserdata, void* (*)(lua_State*, int));
CHECK(lua_touserdatatagged, void* (*)(lua_State*, int, int));
CHECK(lua_tovector, const float* (*)(lua_State*, int));
CHECK(lua_type, int (*)(lua_State*, int));
CHECK(lua_unref, int (*)(lua_State*, int));
CHECK(lua_userdatatag, int (*)(lua_State*, int));
CHECK(lua_xmove, void (*)(lua_State*, lua_State*, int));
CHECK(lua_xpush, void (*)(lua_State*, lua_State*, int));
CHECK(lua_yield, int (*)(lua_State*, int));

CHECK(luaL_checkany, void (*)(lua_State*, int));
CHECK(luaL_checkboolean, int (*)(lua_State*, int));
CHECK(luaL_checklstring, const char* (*)(lua_State*, int, size_t*));
CHECK(luaL_checkstack, void (*)(lua_State*, int, const char*));
CHECK(luaL_checknumber, double (*)(lua_State*, int));
CHECK(luaL_openlibs, void (*)(lua_State*));
CHECK(luaL_sandbox, void (*)(lua_State*));
CHECK(luaL_sandboxthread, void (*)(lua_State*));
CHECK(luaL_tolstring, const char* (*)(lua_State*, int, size_t*));
CHECK(luaL_typename, const char* (*)(lua_State*, int));
CHECK(luaL_where, void (*)(lua_State*, int));

CHECK(luau_codegen_compile, void (*)(lua_State*, int));
CHECK(luau_codegen_create, void (*)(lua_State*));
CHECK(luau_codegen_supported, int (*)());
CHECK(luau_compile, char* (*)(const char*, size_t, lua_CompileOptions*, size_t*));
CHECK(luau_load, int (*)(lua_State*, const char*, const char*, size_t, int));
CHECK(lute_compile, int (*)(lua_State*, lute_NativeMemory));
CHECK(lute_configuration_problem, const char* (*)(const char*, size_t));
CHECK(lute_create_span, int (*)(lua_State*));
CHECK(lute_load, int (*)(lua_State*));
CHECK(lute_parse, int (*)(lua_State*, lute_NativeMemory));
CHECK(lute_parse_expression, int (*)(lua_State*, lute_NativeMemory));
CHECK(lute_push_require_with_bare_packages, int (*)(lua_State*, luarequire_Configuration_init, void*));
CHECK(lute_push_require_with_schemes, int (*)(lua_State*, luarequire_Configuration_init, void*));
CHECK(lute_resolve_module, int (*)(lua_State*, luarequire_Configuration_init, void*, bool, bool));
CHECK(lute_type_of_module, int (*)(lua_State*, lute_ModuleFiles, lute_NativeMemory, double));
CHECK(find_global_requires, const char* (*)(const char*, size_t, unsigned char*));

// These return void, which Rust calls `!`: `[[noreturn]]` is not part of the type everywhere.
static_assert(std::is_void_v<decltype(lua_error(nullptr))>);
static_assert(std::is_void_v<decltype(luaL_typeerrorL(nullptr, 0, static_cast<const char*>(nullptr)))>);

// From here on it is require.rs.

static_assert(NAVIGATE_SUCCESS == 0 && NAVIGATE_AMBIGUOUS == 1 && NAVIGATE_NOT_FOUND == 2);
static_assert(WRITE_SUCCESS == 0 && WRITE_BUFFER_TOO_SMALL == 1 && WRITE_FAILURE == 2);
static_assert(CONFIG_ABSENT == 0 && CONFIG_AMBIGUOUS == 1 && CONFIG_PRESENT_JSON == 2 && CONFIG_PRESENT_LUAU == 3);
static_assert(sizeof(luarequire_NavigateResult) == sizeof(int)); // Rust's c_int
static_assert(sizeof(luarequire_WriteResult) == sizeof(int));
static_assert(sizeof(luarequire_ConfigStatus) == sizeof(int));

using Write = luarequire_WriteResult (*)(lua_State*, void*, char*, size_t, size_t*);

CHECK_FIELD(luarequire_Configuration, 0, is_require_allowed, bool (*)(lua_State*, void*, const char*));
CHECK_FIELD(luarequire_Configuration, 1, reset, luarequire_NavigateResult (*)(lua_State*, void*, const char*));
CHECK_FIELD(luarequire_Configuration, 2, jump_to_alias, luarequire_NavigateResult (*)(lua_State*, void*, const char*));
CHECK_FIELD(luarequire_Configuration, 3, to_alias_override, luarequire_NavigateResult (*)(lua_State*, void*, const char*));
CHECK_FIELD(luarequire_Configuration, 4, to_alias_fallback, luarequire_NavigateResult (*)(lua_State*, void*, const char*));
CHECK_FIELD(luarequire_Configuration, 5, to_parent, luarequire_NavigateResult (*)(lua_State*, void*));
CHECK_FIELD(luarequire_Configuration, 6, to_child, luarequire_NavigateResult (*)(lua_State*, void*, const char*));
CHECK_FIELD(luarequire_Configuration, 7, is_module_present, bool (*)(lua_State*, void*));
CHECK_FIELD(luarequire_Configuration, 8, get_chunkname, Write);
CHECK_FIELD(luarequire_Configuration, 9, get_loadname, Write);
CHECK_FIELD(luarequire_Configuration, 10, get_cache_key, Write);
CHECK_FIELD(luarequire_Configuration, 11, get_config_status, luarequire_ConfigStatus (*)(lua_State*, void*));
CHECK_FIELD(luarequire_Configuration, 12, get_alias, luarequire_WriteResult (*)(lua_State*, void*, const char*, char*, size_t, size_t*));
CHECK_FIELD(luarequire_Configuration, 13, get_config, Write);
CHECK_FIELD(luarequire_Configuration, 14, get_luau_config_timeout, int (*)(lua_State*, void*));
CHECK_FIELD(luarequire_Configuration, 15, load, int (*)(lua_State*, void*, const char*, const char*, const char*));
static_assert(sizeof(luarequire_Configuration) == 16 * sizeof(void*));

CHECK(luarequire_clearcache, int (*)(lua_State*));
CHECK(luarequire_pushrequire, int (*)(lua_State*, luarequire_Configuration_init, void*));
