// What `coroutine.finally` has left for the end of a coroutine, for who resumes that with `lua_resume`. `lua_pushfinalizerfunction` raises the
// error of the coroutine again at the end, and nobody could tell that from a new one.

#include "lapi.h"
#include "lualib.h"
#include "ldo.h"
#include "lgc.h"
#include "lobject.h"
#include "lstate.h"

// Moves that of a coroutine that has ended to another one, as the arguments of `run_finalizers`. Returns how many these are, or 0 if there
// is no room for them. Raises nothing.
extern "C" int move_finalizers(lua_State* from, lua_State* to)
{
    bool has_failed = from->status != LUA_OK;
    int results = has_failed ? 1 : lua_gettop(from);
    if (!lua_checkstack(to, results + 4))
        return 0;
    luaC_threadbarrier(to);
    setthvalue(to, to->top, from);
    to->top++;
    luaD_preparefinalizestate(to, from, has_failed ? FinallyResult::Error : FinallyResult::Finished);
    lua_xmove(from, to, results);
    return results + 4;
}

// Fails only if one of them does, or if there was no room.
extern "C" int run_finalizers(lua_State* L)
{
    if (lua_gettop(L) == 0)
        luaL_error(L, "too many results to invoke finalizer");
    return luaD_runfinalizers(L, /* returnstatus */ true);
}

extern "C" int continue_finalizers(lua_State* L, int status)
{
    if (status != LUA_OK)
        luaD_throw(L, status);
    return luaD_runfinalizers(L, /* returnstatus */ true);
}
