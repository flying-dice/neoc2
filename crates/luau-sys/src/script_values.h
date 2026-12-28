// The metatables of the types that scripts get from `syntax.cpp` and `compile.cpp`.
#pragma once

#include "lua.h"
#include "lualib.h"

// Leaves the metatable of a type, which `fill` completes the first time. The registry only gets it when it is complete: `fill` can
// run out of memory, a script can catch that error, and the next call must not find half a metatable. `fill` gets it on top of
// the stack and leaves it there. It has room for one more value, and must ask for more itself.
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
