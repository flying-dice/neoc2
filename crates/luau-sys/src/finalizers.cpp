// What `coroutine.finally` has left for the end of a coroutine, for who resumes that with `lua_resume`. `lua_pushfinalizerfunction` raises the
// error of the coroutine again at the end, and nobody could tell that from a new one.

#include "lapi.h"
#include "lualib.h"
#include "ldo.h"
#include "lgc.h"
#include "lobject.h"
#include "lstate.h"

// What `luaD_runfinalizers` wants below the results: the coroutine, and what `luaD_preparefinalizestate` pushes, which is the list, the
// place in it, and how the coroutine has ended.
constexpr int kBelowResults = 4;

// Moves that of a coroutine that has ended to another one, as the arguments of `run_finalizers`. Returns how many these are, or 0 if there
// is no room for them. The first one has nothing left in any case. Raises nothing.
extern "C" int move_finalizers(lua_State* from, lua_State* to)
{
    bool has_failed = from->status != LUA_OK;
    int results = has_failed ? 1 : lua_gettop(from);
    if (!lua_checkstack(to, results + kBelowResults))
    {
        lua_settop(from, 0);
        from->finalizers = nullptr;
        return 0;
    }
    luaC_threadbarrier(to);
    setthvalue(to, to->top, from);
    to->top++;
    luaD_preparefinalizestate(to, from, has_failed ? FinallyResult::Error : FinallyResult::Finished);
    lua_xmove(from, to, results);
    return results + kBelowResults;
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
