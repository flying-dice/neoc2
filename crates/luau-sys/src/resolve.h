// The way to a module, for Lute's `resolveModule` and `typeofModule`. Luau's library finds the module, but has no function in C that does so
// without loading it. And what a bare name is, which `require` takes too for a host that has bare packages.
#pragma once

#include <optional>
#include <string>
#include <string_view>
#include <utility>

#include "../../../vendor/luau/Require/src/Navigation.h"

#include "lua.h"

#include "Luau/Require.h"

struct RequireErrorCapturer : Luau::Require::ErrorHandler
{
    std::string error;

    void reportError(std::string message) override
    {
        error = std::move(message);
    }
};

// Whether this is a name that can stand for the alias of that name, without its `@`. The same as `is_valid` in
// `crates/neoc-install/src/names.rs`.
inline bool isBareName(std::string_view name)
{
    constexpr std::string_view allowed = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_.";
    return name.find_first_not_of(allowed) == std::string_view::npos && name.find_first_not_of('.') != std::string_view::npos;
}

// The path of the module that a script gets with `requirePath`. Without one, `error` says why.
inline std::optional<std::string> findModule(
    lua_State* L,
    luarequire_Configuration_init init,
    void* ctx,
    std::string requirePath,
    std::string requirerChunkname,
    bool canBeBare,
    std::string& error
)
{
    if (canBeBare && isBareName(requirePath))
        requirePath.insert(0, "@");
    luarequire_Configuration config = {};
    init(&config);
    Luau::Require::RuntimeNavigationContext context{&config, L, ctx, std::move(requirerChunkname)};
    RequireErrorCapturer errorCapturer;
    Luau::Require::Navigator navigator{context, errorCapturer};
    if (navigator.navigate(std::move(requirePath)) == Luau::Require::Navigator::Status::ErrorReported)
    {
        error = std::move(errorCapturer.error);
        return std::nullopt;
    }
    std::optional<std::string> path = context.getChunkname();
    // Such as for one with a zero byte.
    if (!path)
        error = "the module has no path that a script can have";
    return path;
}
