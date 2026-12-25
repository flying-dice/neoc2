// What a script gives and gets, for `syntax.cpp` and `compile.cpp`.
#pragma once

#include "lua.h"
#include "lualib.h"

#include <cstddef>
#include <cstring>
#include <string_view>

// A text without a zero byte, which Luau would take for its end, so that what is behind it would get lost. `refusal` is the
// error for one that has it. The text is in the memory of the VM, for as long as the argument is there.
inline std::string_view checkText(lua_State* L, int index, const char* refusal)
{
    size_t size = 0;
    const char* text = luaL_checklstring(L, index, &size);
    if (memchr(text, 0, size))
        luaL_argerror(L, index, refusal);
    return {text, size};
}

inline std::string_view checkSource(lua_State* L, int index)
{
    return checkText(L, index, "a source cannot have a zero byte");
}

// Leaves the metatable of a type, which `fill` completes the first time. Only then does the registry get it: a script can
// catch it if memory runs out before, and must not find half of one later.
template<typename F>
void pushMetatable(lua_State* L, const char* type, F fill)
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
