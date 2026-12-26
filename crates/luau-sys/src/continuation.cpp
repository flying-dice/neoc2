// What Luau's own functions for C functions leave out.

#include "lapi.h"
#include "lobject.h"
#include "lstate.h"

// What Luau calls when the C function at this index can go on, or nothing if it has none. The counterpart of `lua_tocfunction`.
extern "C" lua_Continuation continuation_at(lua_State* L, int index)
{
    const TValue* value = luaA_toobject(L, index);
    return value && iscfunction(value) ? clvalue(value)->c.cont : nullptr;
}
