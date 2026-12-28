// What can fail on the stack of another state.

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
