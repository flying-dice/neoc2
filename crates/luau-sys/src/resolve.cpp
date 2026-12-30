// Lute's `resolveModule`, from `lute/luau/src/resolvemodule.cpp` at version 1.0.0, under the MIT license, see
// `LICENSE-LUTE` in this crate. And Luau's `require` for a host that has bare packages.

#include "resolve.h"

#include "../../../vendor/luau/Require/src/RequireImpl.h"

#include "lua.h"
#include "lualib.h"

#include "lute.h"

#include <algorithm>
#include <optional>
#include <string>
#include <string_view>
#include <utility>

// Luau's `require`, but a bare name is the alias of that name. This runs in the frame of the library's function, with its upvalues, so
// all else is up to that one. It can raise an error for memory, so nothing here has a destructor.
static int requireWithBarePackages(lua_State* L)
{
    if (lua_type(L, 1) == LUA_TSTRING)
    {
        size_t length = 0;
        const char* name = lua_tolstring(L, 1, &length);
        if (isBareName(std::string_view(name, length)))
        {
            lua_pushliteral(L, "@");
            lua_pushvalue(L, 1);
            lua_concat(L, 2);
            lua_replace(L, 1);
        }
    }
    return Luau::Require::lua_require(L);
}

extern "C"
{

int lute_push_require_with_bare_packages(lua_State* L, luarequire_Configuration_init init, void* ctx)
{
    // The library makes its function, so that its two upvalues are as that one needs them.
    luarequire_pushrequire(L, init, ctx);
    int library = lua_gettop(L);
    if (lua_getupvalue(L, library, 3))
        luaL_error(L, "Luau's `require` has more upvalues than two");
    lua_getupvalue(L, library, 1);
    lua_getupvalue(L, library, 2);
    lua_pushcclosurek(L, requireWithBarePackages, "require", 2, Luau::Require::lua_requirecont);
    lua_remove(L, library);
    return 1;
}

int lute_resolve_module(lua_State* L, luarequire_Configuration_init init, void* ctx, bool hasBarePackages)
{
    // As for `require`, only a text can be a bare name, and only all of it: Lute also takes a number, and reads up to a zero byte.
    bool isText = lua_type(L, 1) == LUA_TSTRING;
    std::string requirePath = luaL_checkstring(L, 1);
    bool canBeBare = hasBarePackages && isText && requirePath.size() == size_t(lua_objlen(L, 1));
    std::string requirerChunkname = luaL_checkstring(L, 2);
    if (requirerChunkname.empty() || requirerChunkname[0] != '@')
        luaL_error(L, "requirer chunkname must start with '@'");
#ifndef _WIN32
    // One at the start is not the root for Lute, which only looks for a `/` there.
    if (requirerChunkname[1] == '\\')
        requirerChunkname.insert(1, ".");
#endif
    // Lute also reads a `\` as a `/`, on every system, but only later, where it splits the path.
    std::replace(requirerChunkname.begin(), requirerChunkname.end(), '\\', '/');

    std::string error;
    std::optional<std::string> path = findModule(L, init, ctx, std::move(requirePath), std::move(requirerChunkname), canBeBare, error);
    if (!path)
        luaL_error(L, "%s", error.c_str());
    lua_pushlstring(L, path->c_str(), path->size());
    return 1;
}

} // extern "C"
