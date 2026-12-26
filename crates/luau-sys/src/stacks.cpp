// Room on the stack of another state.

#include "ldo.h"
#include "lua.h"

static void grow(lua_State* L, void* size)
{
    lua_rawcheckstack(L, *static_cast<int*>(size));
}

// `lua_rawcheckstack` raises an error on the state that it is for if there is no memory. Luau requires that what catches an error is for the state
// that raised it, so this catches it there, and raises it on `L`.
extern "C" void make_room_on_other(lua_State* L, lua_State* other, int size)
{
    int status = luaD_rawrunprotected(other, grow, &size);
    if (status != LUA_OK)
        luaD_throw(L, status);
}
