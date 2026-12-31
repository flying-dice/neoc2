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

// Whether this can follow the colon of a scheme: a bare name, or `//` and two of them with a `/` between. Takes that `//` away.
static bool takeSchemePath(std::string_view& path)
{
    if (path.substr(0, 2) != "//")
        return isBareName(path);
    path.remove_prefix(2);
    size_t slash = path.find('/');
    return slash != std::string_view::npos && isBareName(path.substr(0, slash)) && isBareName(path.substr(slash + 1));
}

// The same for a name with a scheme: `shop:pears` is `@shop/pears`, and `shop://fruit/pears` is `@shop/fruit/pears`.
static int requireWithSchemes(lua_State* L)
{
    if (lua_type(L, 1) == LUA_TSTRING)
    {
        size_t length = 0;
        const char* text = lua_tolstring(L, 1, &length);
        std::string_view name(text, length);
        size_t colon = name.find(':');
        std::string_view path = colon == std::string_view::npos ? std::string_view() : name.substr(colon + 1);
        if (isBareName(name.substr(0, colon)) && takeSchemePath(path))
        {
            lua_pushliteral(L, "@");
            lua_pushlstring(L, text, colon);
            lua_pushliteral(L, "/");
            lua_pushlstring(L, path.data(), path.size());
            lua_concat(L, 4);
            lua_replace(L, 1);
        }
    }
    return Luau::Require::lua_require(L);
}

// Pushes one of these two in place of the library's own.
static int pushRequireAs(lua_State* L, lua_CFunction function, luarequire_Configuration_init init, void* ctx)
{
    // The library makes its function, so that its two upvalues are as that one needs them.
    luarequire_pushrequire(L, init, ctx);
    int library = lua_gettop(L);
    if (lua_getupvalue(L, library, 3))
        luaL_error(L, "Luau's `require` has more upvalues than two");
    lua_getupvalue(L, library, 1);
    lua_getupvalue(L, library, 2);
    lua_pushcclosurek(L, function, "require", 2, Luau::Require::lua_requirecont);
    lua_remove(L, library);
    return 1;
}

extern "C"
{

int lute_push_require_with_bare_packages(lua_State* L, luarequire_Configuration_init init, void* ctx)
{
    return pushRequireAs(L, requireWithBarePackages, init, ctx);
}

int lute_push_require_with_schemes(lua_State* L, luarequire_Configuration_init init, void* ctx)
{
    return pushRequireAs(L, requireWithSchemes, init, ctx);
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
