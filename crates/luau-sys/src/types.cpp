// `typeofModule` of Lute 1.0.0, on Luau's type checker. Lute's own `type.cpp` makes the tables from the types.

#include <exception>
#include <optional>
#include <string>
#include <unordered_map>

#include "Luau/Ast.h"
#include "Luau/BuiltinDefinitions.h"
#include "Luau/Config.h"
#include "Luau/ConfigResolver.h"
#include "Luau/FileResolver.h"
#include "Luau/Frontend.h"
#include "Luau/LuauConfig.h"
#include "Luau/Type.h"

#include "lua.h"
#include "lualib.h"

#include "lute/type.h"

namespace
{

// The files as `require` finds them, through two functions for scripts to call.
struct Files
{
    lua_State* L;
    // Returns the text of a file, or nil.
    lua_CFunction read;
    // As `resolveModule` of `@lute/luau`.
    lua_CFunction resolve;

    std::optional<std::string> readFile(const std::string& name) const
    {
        lua_pushcfunction(L, read, "read");
        lua_pushlstring(L, name.data(), name.size());
        lua_call(L, 1, 1);
        return popText();
    }

    std::optional<std::string> resolveModule(const std::string& required, const std::string& script) const
    {
        lua_pushcfunction(L, resolve, "resolve");
        lua_pushlstring(L, required.data(), required.size());
        std::string name = "@" + script;
        lua_pushlstring(L, name.data(), name.size());
        if (lua_pcall(L, 2, 1, 0) == LUA_OK)
            return popText();
        // As in Lute, what comes from a module that is not there has no type, which is an error if it is returned.
        lua_pop(L, 1);
        return std::nullopt;
    }

private:
    std::optional<std::string> popText() const
    {
        std::optional<std::string> result;
        size_t size = 0;
        if (const char* text = lua_tolstring(L, -1, &size))
            result.emplace(text, size);
        lua_pop(L, 1);
        return result;
    }
};

struct ModuleFiles : Luau::FileResolver
{
    explicit ModuleFiles(const Files& files)
        : files(files)
    {
    }

    std::optional<Luau::SourceCode> readSource(const Luau::ModuleName& name) override
    {
        std::optional<std::string> source = files.readFile(name);
        if (!source)
            return std::nullopt;
        return Luau::SourceCode{std::move(*source), Luau::SourceCode::Module};
    }

    std::optional<Luau::ModuleInfo> resolveModule(
        const Luau::ModuleInfo* script,
        Luau::AstExpr* required,
        const Luau::TypeCheckLimits&
    ) override
    {
        const Luau::AstExprConstantString* path = required->as<Luau::AstExprConstantString>();
        if (!path)
            return std::nullopt;
        std::optional<std::string> name = files.resolveModule(std::string(path->value.data, path->value.size), script->name);
        if (!name)
            return std::nullopt;
        return Luau::ModuleInfo{std::move(*name)};
    }

    const Files& files;
};

// The configurations of the folders around a module, of which the closest wins. They can ask for strict types.
struct ConfigurationFiles : Luau::ConfigResolver
{
    explicit ConfigurationFiles(const Files& files)
        : files(files)
    {
        outermost.mode = Luau::Mode::NoCheck;
    }

    const Luau::Config& getConfig(const Luau::ModuleName& name, const Luau::TypeCheckLimits& limits) const override
    {
        std::optional<std::string> around = folderAround(name);
        if (!around)
            return outermost;

        const std::string& folder = *around;
        if (auto known = configurations.find(folder); known != configurations.end())
            return known->second;

        Luau::Config result = getConfig(folder, limits);
        std::string start = folder.empty() || folder.back() == '/' ? folder : folder + "/";
        std::optional<std::string> json = files.readFile(start + Luau::kConfigName);
        std::optional<std::string> luau = files.readFile(start + Luau::kLuauConfigName);
        // Nothing here needs the aliases, but without this option the first one counts as an error.
        Luau::ConfigOptions::AliasOptions aliases{folder, true};
        // As in Lute, what comes before an error counts, and two in one folder do not.
        if (json && !luau)
            Luau::parseConfig(*json, result, Luau::ConfigOptions{false, aliases});
        else if (luau && !json)
            Luau::extractLuauConfig(*luau, result, aliases, Luau::InterruptCallbacks{});
        return configurations[folder] = std::move(result);
    }

private:
    // As in Lute, a relative path ends at the working folder, which is empty here. Nothing is around the
    // root.
    static std::optional<std::string> folderAround(const std::string& path)
    {
#ifdef _WIN32
        const char* separators = "\\/";
#else
        const char* separators = "/";
#endif
        if (path.empty() || path == "/")
            return std::nullopt;
#ifdef _WIN32
        // Such as `C:`.
        if (path.size() == 2 && path.back() == ':')
            return std::nullopt;
#endif
        size_t end = path.find_last_of(separators);
        if (end == std::string::npos)
            return "";
        return end == 0 ? "/" : path.substr(0, end);
    }

    const Files& files;
    Luau::Config outermost;
    mutable std::unordered_map<std::string, Luau::Config> configurations;
};

} // namespace

// For a script to call with the path of a module. Leaves the types that it returns, or nil if there is no such module.
extern "C" int lute_type_of_module(lua_State* L, lua_CFunction read, lua_CFunction resolve)
{
    size_t size = 0;
    const char* text = luaL_checklstring(L, 1, &size);
    std::string path(text, size);
    // What reads the files takes such a byte for the end of a path.
    if (path.find('\0') != std::string::npos)
        luaL_argerror(L, 1, "a path cannot have a zero byte");

    Files files{L, read, resolve};
    ModuleFiles moduleFiles(files);
    ConfigurationFiles configurationFiles(files);
    Luau::FrontendOptions options;
    options.retainFullTypeGraphs = true;
    // The types that Lute 1.0.0 returns are those of the old solver.
    Luau::Frontend frontend(Luau::SolverMode::Old, &moduleFiles, &configurationFiles, options);
    Luau::registerBuiltinGlobals(frontend, frontend.globals);
    Luau::freeze(frontend.globals.globalTypes);

    std::string problem;
    try
    {
        frontend.check(path);
    }
    catch (const Luau::InternalCompilerError& error)
    {
        problem = error.what();
    }
    if (!problem.empty())
        luaL_error(L, "the type checker failed: %s", problem.c_str());

    if (Luau::ModulePtr module = frontend.moduleResolver.getModule(path))
        Luau::serializeTypePack(L, module->returnType);
    else
        lua_pushnil(L);
    return 1;
}
