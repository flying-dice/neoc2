// `typeofModule` of Lute 1.0.0, on Luau's type checker. Lute's own `type.cpp` makes the tables from the types.

#include <chrono>
#include <optional>
#include <string>
#include <unordered_map>
#include <utility>

#include "Luau/Ast.h"
#include "Luau/BuiltinDefinitions.h"
#include "Luau/BytecodeBuilder.h"
#include "Luau/Compiler.h"
#include "Luau/Config.h"
#include "Luau/ConfigResolver.h"
#include "Luau/FileResolver.h"
#include "Luau/Frontend.h"
#include "Luau/LuauConfig.h"
#include "Luau/Parser.h"
#include "Luau/Type.h"

#include "lua.h"
#include "lualib.h"

#include "lute/type.h"

#include "native_memory.h"
#include "syntax_depth.h"

// As in `lib.rs`, which says what each of them does.
struct lute_ModuleFiles
{
    lua_CFunction read;
    lua_CFunction resolve;
    lua_CFunction configurations;
    int (*prepare_configuration)(lua_State*);
};

namespace
{

using Clock = std::chrono::steady_clock;

// The files as `require` finds them.
struct Files
{
    lua_State* L;
    lute_ModuleFiles functions;

    std::optional<std::string> readFile(const std::string& name) const
    {
        lua_pushcfunction(L, functions.read, "read");
        lua_pushlstring(L, name.data(), name.size());
        lua_call(L, 1, 1);
        return popText();
    }

    std::optional<std::string> resolveModule(const std::string& required, const std::string& script) const
    {
        lua_pushcfunction(L, functions.resolve, "resolve");
        lua_pushlstring(L, required.data(), required.size());
        std::string name = "@" + script;
        lua_pushlstring(L, name.data(), name.size());
        int status = lua_pcall(L, 2, 1, 0);
        if (status == LUA_OK)
            return popText();
        // This says nothing about the module.
        if (status == LUA_ERRMEM)
            lua_error(L);
        // As in Lute, what comes from a module that is not there has no type, which is an error if it is returned.
        lua_pop(L, 1);
        return std::nullopt;
    }

    // Changes `result` by each configuration around a module, from the outermost to the closest.
    void readConfigurations(const std::string& name, Luau::Config& result) const
    {
        lua_pushcfunction(L, functions.configurations, "configurations");
        lua_pushlstring(L, name.data(), name.size());
        lua_call(L, 1, 1);
        // Nothing here needs the aliases, but without this option the first one counts as an error.
        Luau::ConfigOptions::AliasOptions aliases{"", true};
        for (int i = 1; lua_rawgeti(L, -1, i) != LUA_TNIL; i += 2)
        {
            size_t size = 0;
            const char* text = lua_tolstring(L, -1, &size);
            std::string configuration(text, size);
            bool isLuau = lua_rawgeti(L, -2, i + 1) == LUA_TBOOLEAN && lua_toboolean(L, -1);
            lua_pop(L, 2);
            // As in Lute, what comes before an error counts.
            if (isLuau)
                runConfiguration(configuration, result, aliases);
            else
                Luau::parseConfig(configuration, result, Luau::ConfigOptions{false, aliases});
        }
        lua_pop(L, 2);
    }

private:
    // Nothing for a source that is wrong, nested too deeply, or too large for the VM of a configuration.
    static std::optional<std::string> compileConfiguration(const std::string& source)
    {
        // The limit of that VM only counts once it has the bytecode. Loaded, small constants take about 16 times as much.
        constexpr size_t kMostBytecode = size_t(4) << 20;

        Luau::Allocator allocator;
        Luau::AstNameTable names(allocator);
        Luau::ParseResult result = Luau::Parser::parse(source.data(), source.size(), names, allocator);
        if (!result.errors.empty() || findTooDeep(result.root))
            return std::nullopt;
        try
        {
            Luau::BytecodeBuilder bytecode;
            Luau::compileOrThrow(bytecode, result, names, Luau::CompileOptions{});
            if (bytecode.getBytecode().size() > kMostBytecode)
                return std::nullopt;
            return bytecode.getBytecode();
        }
        catch (const Luau::CompileError&)
        {
            return std::nullopt;
        }
    }

    // As `require` does it.
    void runConfiguration(const std::string& source, Luau::Config& result, const Luau::ConfigOptions::AliasOptions& aliases) const
    {
        std::optional<std::string> bytecode = compileConfiguration(source);
        if (!bytecode)
            return;

        Clock::time_point end;
        Luau::InterruptCallbacks callbacks;
        callbacks.initCallback = [&](lua_State* configuration)
        {
            end = Clock::now() + std::chrono::milliseconds(functions.prepare_configuration(configuration));
            // `prepare_configuration` has made sure that each coroutine gets the same.
            lua_setthreaddata(configuration, &end);
        };
        callbacks.interruptCallback = [](lua_State* configuration, int collection)
        {
            // A garbage collection must not be left with an error.
            if (collection >= 0)
                return;
            if (Clock::now() >= *static_cast<Clock::time_point*>(lua_getthreaddata(configuration)))
                luaL_errorL(configuration, "configuration execution timed out");
        };
        Luau::extractLuauConfigFromBytecode(*bytecode, result, aliases, callbacks);
    }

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

struct ModuleFinder : Luau::FileResolver
{
    explicit ModuleFinder(const Files& files)
        : files(files)
    {
    }

    std::optional<Luau::SourceCode> readSource(const Luau::ModuleName& name) override
    {
        std::optional<std::string> source = files.readFile(name);
        if (!source)
            return std::nullopt;
        // The frontend goes through the tree as soon as it has one, so this needs one of its own.
        Luau::Allocator allocator;
        Luau::AstNameTable names(allocator);
        Luau::ParseResult result = Luau::Parser::parse(source->data(), source->size(), names, allocator);
        // After some errors the parser gives up, and gives no tree. The frontend knows that.
        if (result.root)
            checkDepth(files.L, result.root);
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

// The configurations of the folders around a module. Each starts with what the one around it says, and changes that. They
// can ask for strict types.
struct ConfigurationFiles : Luau::ConfigResolver
{
    explicit ConfigurationFiles(const Files& files)
        : files(files)
    {
    }

    const Luau::Config& getConfig(const Luau::ModuleName& name, const Luau::TypeCheckLimits&) const override
    {
        // By the whole name, because only the host knows which part of it is the folder.
        auto [entry, isNew] = configurations.try_emplace(name);
        if (isNew)
        {
            // As in Lute: without a configuration, what a module returns has a type only as far as Luau can tell that without
            // checking it.
            entry->second.mode = Luau::Mode::NoCheck;
            files.readConfigurations(name, entry->second);
        }
        return entry->second;
    }

private:
    const Files& files;
    // It does not move what is in it.
    mutable std::unordered_map<std::string, Luau::Config> configurations;
};

static int typeOfModule(lua_State* L, lute_ModuleFiles functions)
{
    size_t size = 0;
    const char* text = luaL_checklstring(L, 1, &size);
    std::string path(text, size);
    // What reads the files takes such a byte for the end of a path.
    if (path.find('\0') != std::string::npos)
        luaL_argerror(L, 1, "a path cannot have a zero byte");

    Files files{L, functions};
    ModuleFinder moduleFinder(files);
    ConfigurationFiles configurationFiles(files);
    Luau::FrontendOptions options;
    options.retainFullTypeGraphs = true;
    // The types that Lute 1.0.0 returns are those of the old solver.
    Luau::Frontend frontend(Luau::SolverMode::Old, &moduleFinder, &configurationFiles, options);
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
    // Not in the `catch`, because an error of Luau is an exception as well.
    if (!problem.empty())
        luaL_error(L, "the type checker failed: %s", problem.c_str());

    if (Luau::ModulePtr module = frontend.moduleResolver.getModule(path))
        Luau::serializeTypePack(L, module->returnType);
    else
        lua_pushnil(L);
    return 1;
}

} // namespace

// For a script to call with the path of a module. Leaves the types that it returns, or nil if there is no such module.
extern "C" int lute_type_of_module(lua_State* L, lute_ModuleFiles functions, lute_NativeMemory memory)
{
    return withNativeMemory(
        L,
        memory,
        [functions](lua_State* L)
        {
            return typeOfModule(L, functions);
        }
    );
}
