// What can fail on the stack of another state, or must not be done with it.

#include "ldo.h"
#include "lgc.h"
#include "lobject.h"
#include "lstate.h"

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

// Whether a collection has found that nothing reaches this coroutine, and has yet to free it. Its upvalues are closed or gone then, but it still has a list of them.
extern "C" int is_about_to_be_freed(lua_State* L)
{
    return isdead(L->global, obj2gco(L));
}

// Makes a coroutine that waits one that has failed, so that nothing can resume it, and nothing runs that it has left for its end. This changes nothing that running code can use, not even native code, so it is
// possible in `interrupt`. `lua_resetthread` has to follow later, which closes its upvalues.
extern "C" void fail_suspended(lua_State* L)
{
    L->status = LUA_ERRRUN;
    L->finalizers = nullptr;
    // `coroutine.close` returns the error from the top. Each stack has room for a few values more than its functions may use.
    setnilvalue(L->top);
    L->top++;
}

// As in `lib.rs`.
static const int RESUME_WITH_ERROR = -1;
static const int RESUME_WITHOUT_MEMORY = -2;

struct Resumption
{
    lua_State* from;
    int arguments;
    int status;
};

static void resume(lua_State* L, void* data)
{
    Resumption* resumption = static_cast<Resumption*>(data);
    resumption->status =
        resumption->arguments == RESUME_WITH_ERROR ? lua_resumeerror(L, resumption->from) : lua_resume(L, resumption->from, resumption->arguments);
}

// `lua_resume` catches what the coroutine raises. But if that cannot be resumed, it makes a text for that before, which can fail for lack of memory.
extern "C" int resume_other(lua_State* other, lua_State* from, int arguments)
{
    Resumption resumption = {from, arguments, LUA_OK};
    return luaD_rawrunprotected(other, resume, &resumption) == LUA_OK ? resumption.status : RESUME_WITHOUT_MEMORY;
}
