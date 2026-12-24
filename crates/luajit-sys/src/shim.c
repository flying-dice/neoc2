/* What neoc needs of Luau's C API, on LuaJIT's. For a trial: each part says what it does not do. */

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "lauxlib.h"
#include "lua.h"
#include "lualib.h"
#include "luajit.h"

void flush_stdout(void) { fflush(stdout); }

/* u64 and i64.
 *
 * LuaJIT has no tagged light userdata, and a light userdata has only 47 bits. So each integer is an object of its own in memory, which the collector
 * has to free. Two equal ones are `==` through `__eq`, but they are two different keys of a table. */

typedef struct {
    uint64_t stored;
    int tag;
} Integer;

static const char SHARED[] = "metatable of u64 and i64";
static const char NAMES[] = "names of u64 and i64";

static Integer *to_integer(lua_State *L, int index)
{
    if (lua_type(L, index) != LUA_TUSERDATA || !lua_getmetatable(L, index)) return NULL;
    lua_pushlightuserdata(L, (void *)SHARED);
    lua_rawget(L, LUA_REGISTRYINDEX);
    int same = lua_rawequal(L, -1, -2);
    lua_pop(L, 2);
    return same ? lua_touserdata(L, index) : NULL;
}

static int integers_equal(lua_State *L)
{
    Integer *a = to_integer(L, 1), *b = to_integer(L, 2);
    lua_pushboolean(L, a && b && a->tag == b->tag && a->stored == b->stored);
    return 1;
}

int nc_lua_lightuserdatatag(lua_State *L, int index)
{
    Integer *integer = to_integer(L, index);
    return integer ? integer->tag : -1;
}

void *nc_lua_tolightuserdata(lua_State *L, int index)
{
    Integer *integer = to_integer(L, index);
    return integer ? (void *)integer->stored : NULL;
}

void nc_lua_pushlightuserdatatagged(lua_State *L, void *value, int tag)
{
    Integer *integer = lua_newuserdata(L, sizeof(Integer));
    integer->stored = (uint64_t)value;
    integer->tag = tag;
    lua_pushlightuserdata(L, (void *)SHARED);
    lua_rawget(L, LUA_REGISTRYINDEX);
    lua_setmetatable(L, -2); /* nil before the types are added */
}

/* In Luau all light userdata share the metatable that one gets. */
int nc_lua_setmetatable(lua_State *L, int index)
{
    if (lua_type(L, index) == LUA_TUSERDATA) {
        lua_pushcfunction(L, integers_equal);
        lua_setfield(L, -2, "__eq");
        lua_pushlightuserdata(L, (void *)SHARED);
        lua_pushvalue(L, -2);
        lua_rawset(L, LUA_REGISTRYINDEX);
    }
    return lua_setmetatable(L, index);
}

static void push_names(lua_State *L)
{
    lua_pushlightuserdata(L, (void *)NAMES);
    lua_rawget(L, LUA_REGISTRYINDEX);
    if (!lua_isnil(L, -1)) return;
    lua_pop(L, 1);
    lua_newtable(L);
    lua_pushlightuserdata(L, (void *)NAMES);
    lua_pushvalue(L, -2);
    lua_rawset(L, LUA_REGISTRYINDEX);
}

const char *nc_lua_getlightuserdataname(lua_State *L, int tag)
{
    push_names(L);
    lua_rawgeti(L, -1, tag);
    const char *name = lua_tostring(L, -1); /* the table keeps it */
    lua_pop(L, 2);
    return name;
}

void nc_lua_setlightuserdataname(lua_State *L, int tag, const char *name)
{
    push_names(L);
    lua_pushstring(L, name);
    lua_rawseti(L, -2, tag);
    lua_pop(L, 1);
}

const char *nc_luaL_typename(lua_State *L, int index)
{
    Integer *integer = to_integer(L, index);
    return integer ? nc_lua_getlightuserdataname(L, integer->tag) : luaL_typename(L, index);
}

/* Arguments, with the words of Luau's errors. */

void nc_luaL_typeerrorL(lua_State *L, int argument, const char *expected)
{
    const char *name = lua_tostring(L, lua_upvalueindex(1)); /* set_function in state.rs keeps it there */
    if (lua_type(L, argument) == LUA_TNONE) luaL_error(L, "missing argument #%d to '%s' (%s expected)", argument, name, expected);
    luaL_error(L, "invalid argument #%d to '%s' (%s expected, got %s)", argument, name, expected, nc_luaL_typename(L, argument));
}

double nc_luaL_checknumber(lua_State *L, int argument)
{
    double number = lua_tonumber(L, argument);
    if (number == 0 && !lua_isnumber(L, argument)) nc_luaL_typeerrorL(L, argument, "number");
    return number;
}

const char *nc_luaL_checklstring(lua_State *L, int argument, size_t *size)
{
    const char *text = lua_tolstring(L, argument, size);
    if (!text) nc_luaL_typeerrorL(L, argument, "string");
    return text;
}

const char *nc_luaL_tolstring(lua_State *L, int index, size_t *size)
{
    if (index < 0 && index > LUA_REGISTRYINDEX) index += lua_gettop(L) + 1;
    if (luaL_callmeta(L, index, "__tostring")) {
        if (!lua_isstring(L, -1)) luaL_error(L, "'__tostring' must return a string");
        return lua_tolstring(L, -1, size);
    }
    switch (lua_type(L, index)) {
    case LUA_TNUMBER:
    case LUA_TSTRING:
        lua_pushvalue(L, index);
        break;
    case LUA_TBOOLEAN:
        lua_pushstring(L, lua_toboolean(L, index) ? "true" : "false");
        break;
    case LUA_TNIL:
        lua_pushliteral(L, "nil");
        break;
    default:
        lua_pushfstring(L, "%s: %p", luaL_typename(L, index), lua_topointer(L, index));
    }
    return lua_tolstring(L, -1, size);
}

/* The name is for Luau's stack traces, and the continuation for functions that yield. neoc passes no continuation. */
void nc_lua_pushcclosurek(lua_State *L, lua_CFunction f, const char *name, int upvalues, void *continuation)
{
    (void)name, (void)continuation;
    lua_pushcclosure(L, f, upvalues);
}

/* Keeping scripts apart. */

/* LuaJIT has no read-only tables. A script can change what all scripts share. */
void nc_lua_setreadonly(lua_State *L, int index, int enabled) { (void)L, (void)index, (void)enabled; }
void nc_luaL_sandbox(lua_State *L) { (void)L; }

/* Gives a thread globals of its own, which fall back on the shared ones. */
void nc_luaL_sandboxthread(lua_State *L)
{
    lua_newtable(L);
    lua_newtable(L);
    lua_pushvalue(L, LUA_GLOBALSINDEX);
    lua_setfield(L, -2, "__index");
    lua_setmetatable(L, -2);
    lua_replace(L, LUA_GLOBALSINDEX);
}

static int typename_of(lua_State *L)
{
    luaL_checkany(L, 1);
    lua_pushstring(L, nc_luaL_typename(L, 1));
    return 1;
}

/* Only what Luau has too. `ffi`, `io`, `package`, most of `os` and loading bytecode would let a script do anything to the program. */
void nc_luaL_openlibs(lua_State *L)
{
    static const luaL_Reg LIBRARIES[] = {
        {"", luaopen_base},          {LUA_TABLIBNAME, luaopen_table}, {LUA_STRLIBNAME, luaopen_string},
        {LUA_MATHLIBNAME, luaopen_math}, {LUA_OSLIBNAME, luaopen_os},     {LUA_BITLIBNAME, luaopen_bit},
        {LUA_JITLIBNAME, luaopen_jit}, /* turns the compiler on */
    };
    for (size_t i = 0; i < sizeof LIBRARIES / sizeof *LIBRARIES; i++) {
        lua_pushcfunction(L, LIBRARIES[i].func);
        lua_pushstring(L, LIBRARIES[i].name);
        lua_call(L, 1, 0);
    }
    /* Lets the heap grow to three times what is in use, not twice, before the next collection. Large programs spent up to half their time collecting. */
    lua_gc(L, LUA_GCSETPAUSE, 300);
    lua_register(L, "__typename", typename_of); /* for typeof in prelude.lua */
    lua_pushcfunction(L, luaopen_ffi); /* for prelude.lua, which takes both away again: jit and __ffi */
    lua_call(L, 0, 1);
    lua_setglobal(L, "__ffi");
    static const char *const GLOBALS[] = {"dofile", "load", "loadfile", "loadstring", "module", "require"};
    for (size_t i = 0; i < sizeof GLOBALS / sizeof *GLOBALS; i++) {
        lua_pushnil(L);
        lua_setglobal(L, GLOBALS[i]);
    }
    static const char *const OS[] = {"execute", "exit", "getenv", "remove", "rename", "setlocale", "tmpname"};
    lua_getglobal(L, "os");
    for (size_t i = 0; i < sizeof OS / sizeof *OS; i++) {
        lua_pushnil(L);
        lua_setfield(L, -2, OS[i]);
    }
    lua_getglobal(L, "string");
    lua_pushnil(L);
    lua_setfield(L, -2, "dump");
    lua_pop(L, 2);
}

/* Compiling. LuaJIT reads source when it loads it, so the "bytecode" is a copy of the source. */

char *nc_luau_compile(const char *source, size_t size, void *options, size_t *copy_size)
{
    (void)options;
    char *copy = malloc(size + 1);
    if (copy) memcpy(copy, source, size);
    *copy_size = size;
    return copy;
}

int nc_luau_load(lua_State *L, const char *name, const char *source, size_t size, int environment)
{
    (void)environment;
    return luaL_loadbufferx(L, source, size, name, "t");
}
