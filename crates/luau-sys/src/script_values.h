// What a script gives and gets, for `syntax.cpp` and `compile.cpp`.
#pragma once

#include "lua.h"
#include "lualib.h"

#include "memory_aside.h"

#include <cstddef>
#include <cstring>
#include <string>

namespace
{

// Nothing that we have found needs more: `{a'',a'',` takes 120 bytes of tree for each byte of source.
constexpr size_t kTreeBytesPerSourceByte = 128;

// Leaves a value on the stack, which must stay there as long as anything made of the source is in use.
static std::string checkSourceAndSetMemoryAside(lua_State* L, int index)
{
    size_t size = 0;
    const char* source = luaL_checklstring(L, index, &size);
    // Luau's parser takes one for the end, so what is behind it would get lost.
    if (memchr(source, 0, size))
        luaL_argerror(L, index, "a source cannot have a zero byte");
    setMemoryAside(L, size, kTreeBytesPerSourceByte);
    return std::string(source, size);
}

// Leaves the metatable of a type, which `fill` completes the first time. Only then does the registry get it: a script can
// catch it if memory runs out before, and must not find half of one later.
template<typename F>
static void pushMetatable(lua_State* L, const char* type, F fill)
{
    lua_rawcheckstack(L, 3);

    if (lua_getfield(L, LUA_REGISTRYINDEX, type) != LUA_TNIL)
        return;
    lua_pop(L, 1);
    lua_createtable(L, 0, 2);
    fill(L);
    lua_setreadonly(L, -1, 1);
    lua_pushvalue(L, -1);
    lua_setfield(L, LUA_REGISTRYINDEX, type);
}

} // namespace
