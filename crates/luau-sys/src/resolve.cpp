// Lute's `resolveModule`, from `lute/luau/src/resolvemodule.cpp` at version 1.0.0, under the MIT license, see
// `vendor/lute/LICENSE`.

#include "resolve.h"

#include "lua.h"
#include "lualib.h"

#include "lute.h"

#include <algorithm>
#include <optional>
#include <string>
#include <utility>

extern "C"
{

int lute_resolve_module(lua_State* L, luarequire_Configuration_init init, void* ctx)
{
    std::string requirePath = luaL_checkstring(L, 1);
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
    std::optional<std::string> path = findModule(L, init, ctx, std::move(requirePath), std::move(requirerChunkname), error);
    if (!path)
        luaL_error(L, "%s", error.c_str());
    lua_pushlstring(L, path->c_str(), path->size());
    return 1;
}

} // extern "C"
