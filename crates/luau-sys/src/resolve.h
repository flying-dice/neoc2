// The way to a module, for Lute's `resolveModule` and `typeofModule`. Luau's library finds the module, but has no function in C that does so
// without loading it. For a host that has bare packages or schemes, it takes such a name too, as `require` in `resolve.cpp` does.
#pragma once

#include <optional>
#include <string>
#include <string_view>
#include <utility>

#include "../../../vendor/luau/Require/src/Navigation.h"

#include "lua.h"

#include "Luau/Require.h"

#include "bare_name.h"

struct RequireErrorCapturer : Luau::Require::ErrorHandler
{
    std::string error;

    void reportError(std::string message) override
    {
        error = std::move(message);
    }
};

// A name with a scheme, which stands for `@alias/path`. Both are parts of that name.
struct SchemeName
{
    std::string_view alias;
    std::string_view path;
};

// `shop:pears` is `@shop/pears`, and `shop://fruit/pears` is `@shop/fruit/pears`. Each part must be a bare name. Nothing for any other name.
// `requireWithSchemes` needs that this takes no memory, and that the result has no destructor.
inline std::optional<SchemeName> splitScheme(std::string_view name)
{
    size_t colon = name.find(':');
    if (colon == std::string_view::npos || !isBareName(name.substr(0, colon)))
        return std::nullopt;
    std::string_view path = name.substr(colon + 1);
    if (path.substr(0, 2) == "//")
    {
        path.remove_prefix(2);
        size_t slash = path.find('/');
        if (slash == std::string_view::npos || !isBareName(path.substr(0, slash)) || !isBareName(path.substr(slash + 1)))
            return std::nullopt;
    }
    else if (!isBareName(path))
        return std::nullopt;
    return SchemeName{name.substr(0, colon), path};
}

// The path of the module that a script gets with `requirePath`. Without one, `error` says why.
inline std::optional<std::string> findModule(
    lua_State* L,
    luarequire_Configuration_init init,
    void* ctx,
    std::string requirePath,
    std::string requirerChunkname,
    bool canBeBare,
    bool canHaveScheme,
    std::string& error
)
{
    if (canBeBare && isBareName(requirePath))
        requirePath.insert(0, "@");
    else if (std::optional<SchemeName> name = canHaveScheme ? splitScheme(requirePath) : std::nullopt)
        requirePath = "@" + std::string(name->alias) + "/" + std::string(name->path);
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
