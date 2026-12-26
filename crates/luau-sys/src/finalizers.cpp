// What `coroutine.finally` has left for the end of a coroutine, for who resumes that with `lua_resume`. `lua_pushfinalizerfunction` raises the
// error of the coroutine again at the end, and nobody could tell that from a new one.

#include "lapi.h"
#include "lualib.h"
#include "ldo.h"
#include "lgc.h"
#include "lobject.h"
#include "lstate.h"

// As Luau does at each call of a script, which this may not come to between two finalizers: one can be a function of Rust.
static void check_interrupt(lua_State* L)
{
    if (auto interrupt = AtomicInterrupt::Function(L->global->cb.interrupt))
        interrupt(L, -1);
}

static int run_finalizers(lua_State* L)
{
    // While it runs, a script can get it with `debug.info`. But only its first call has the arguments that it needs, and that is on this state.
    if (lua_tothread(L, lua_upvalueindex(1)) != L)
        luaL_error(L, "finalizer function has already been called");
    lua_pushnil(L);
    lua_replace(L, lua_upvalueindex(1));
    if (lua_gettop(L) == 0)
        luaL_error(L, "too many results to invoke finalizer");
    check_interrupt(L);
    return luaD_runfinalizers(L, /* returnstatus */ true);
}

static int resume_finalizers(lua_State* L, int status)
{
    if (status != LUA_OK)
        luaD_throw(L, status);
    check_interrupt(L);
    return luaD_runfinalizers(L, /* returnstatus */ true);
}

// Gives a new coroutine, `to`, a function with its arguments that runs what one that has ended left. It fails only if a part of that does, or if
// there is no room for the results, which are among the arguments. Returns how many arguments there are. Nothing is left on `from` then.
//
// `from` has its results on its stack, or its error on top. `L` must be running a call, with room for two values. What this raises, it raises there.
extern "C" int move_finalizers(lua_State* L, lua_State* from, lua_State* to)
{
    lua_pushthread(to);
    lua_xmove(to, L, 1);
    lua_pushcclosurek(L, run_finalizers, "finalize", 1, resume_finalizers);
    lua_xmove(L, to, 1);

    bool has_failed = from->status != LUA_OK;
    if (has_failed && lua_gettop(from) == 0)
        luaL_error(L, "the error of the coroutine is gone");
    int results = has_failed ? 1 : lua_gettop(from);
    // With more than enough for what comes below the results.
    if (!lua_checkstack(to, results + LUA_MINSTACK))
    {
        lua_settop(from, 0);
        from->finalizers = nullptr;
        // Without arguments, `run_finalizers` raises an error.
        return 0;
    }
    int before = lua_gettop(to);
    luaC_threadbarrier(to);
    setthvalue(to, to->top, from);
    to->top++;
    luaD_preparefinalizestate(to, from, has_failed ? FinallyResult::Error : FinallyResult::Finished);
    lua_xmove(from, to, results);
    // There can be more below an error.
    lua_settop(from, 0);
    return lua_gettop(to) - before;
}
