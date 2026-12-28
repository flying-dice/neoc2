// Lute's `resolveModule`, from `lute/luau/src/resolvemodule.cpp` at version 1.0.0, under the MIT license, see
// `vendor/lute/LICENSE`. Luau's library finds the module, but has no function in C that does so without loading it.

#include "../../../vendor/luau/Require/src/Navigation.h"

#include "lua.h"
#include "lualib.h"

#include "lute.h"

#include <algorithm>
#include <optional>
#include <string>
#include <utility>

namespace
{

struct ErrorCapturer : Luau::Require::ErrorHandler
{
    std::string error;

    void reportError(std::string message) override
    {
        error = std::move(message);
    }
};

} // namespace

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

    luarequire_Configuration config = {};
    init(&config);
    Luau::Require::RuntimeNavigationContext context{&config, L, ctx, std::move(requirerChunkname)};
    ErrorCapturer errorCapturer;
    Luau::Require::Navigator navigator{context, errorCapturer};
    if (navigator.navigate(std::move(requirePath)) == Luau::Require::Navigator::Status::ErrorReported)
        luaL_error(L, "%s", errorCapturer.error.c_str());

    std::optional<std::string> path = context.getChunkname();
    // Such as for one with a zero byte.
    if (!path)
        luaL_error(L, "the module has no path that a script can have");
    lua_pushlstring(L, path->c_str(), path->size());
    return 1;
}

} // extern "C"
