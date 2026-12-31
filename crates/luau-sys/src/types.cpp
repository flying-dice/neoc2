// Lute's `typeofModule`, from `lute/luau/src` at version 1.0.0: `luau.cpp`, `tcmoduleresolver.cpp`, `configresolver.cpp` and `resolvemodule.cpp`. They are
// under the MIT license, see `LICENSE-LUTE` in this crate. `serialize.cpp` makes the tables from the types. This differs from Lute in these points:
//
// - What Luau's checker takes counts for the memory of the script, see `native_memory.h`.
// - The time limit of a script also ends the checker.
// - Syntax that is nested too deeply is an error, see `syntax_depth.h`. Lute crashes.
// - A `.config.luau` that does not end, or takes too much memory, is left out. Lute goes on for ever.
// - After 500,000 types and properties in a result, a type that is in it already is the same table again. Lute makes another copy of it, until the memory is full.
// - A pipe and a file of over 1 GiB have no source. Lute waits for a program that writes to the pipe before it says so, and crashes with some such files.
// - A folder has no source. In Lute that depends on the file system: on some it is an error, and on others an empty source.
// - There is no library, so `std`, `lute` and `batteries` are names like any other. Lute takes a script whose path starts with one of them for a module of its library.

#include <algorithm>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <cstdio>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <thread>
#include <unordered_map>
#include <utility>
#include <vector>

#include "Luau/Ast.h"
#include "Luau/BuiltinDefinitions.h"
#include "Luau/BytecodeBuilder.h"
#include "Luau/Cancellation.h"
#include "Luau/Compiler.h"
#include "Luau/Config.h"
#include "Luau/ConfigResolver.h"
#include "Luau/FileResolver.h"
#include "Luau/FileUtils.h"
#include "Luau/Frontend.h"
#include "Luau/LuauConfig.h"
#include "Luau/Parser.h"
#include "Luau/Type.h"

#include "lua.h"
#include "lualib.h"

#include "lute.h"
#include "native_memory.h"
#include "resolve.h"
#include "serialize.h"
#include "syntax_depth.h"

namespace
{

using Clock = std::chrono::steady_clock;

// When the script that asks must end.
struct Deadline
{
    Clock::time_point start;
    double seconds;

    bool hasPassed() const
    {
        return Clock::now() >= end();
    }

    // Without a limit, or with a longer one, it is this far away. The clock could not count further than about 292 years.
    Clock::time_point end() const
    {
        constexpr double kLongest = 1e9;

        return start + std::chrono::duration_cast<Clock::duration>(std::chrono::duration<double>(std::min(seconds, kLongest)));
    }
};

// Takes a text, or nil, from the top of the stack.
static std::optional<std::string> popText(lua_State* L)
{
    std::optional<std::string> result;
    size_t size = 0;
    if (const char* text = lua_tolstring(L, -1, &size))
        result.emplace(text, size);
    lua_pop(L, 1);
    return result;
}

// The same for the text of a file. As in Lute, without a first line for Unix, such as `#!/usr/bin/env lute`.
static std::optional<std::string> popSource(lua_State* L)
{
    std::optional<std::string> result = popText(L);
    if (result && result->size() > 2 && (*result)[0] == '#' && (*result)[1] == '!')
        result->erase(0, result->find('\n'));
    return result;
}

static std::optional<std::string> readFile(lua_State* L, const lute_ModuleFiles& files, const std::string& path)
{
    files.push_file(L, files.context, path.c_str());
    return popSource(L);
}

struct CompiledConfiguration
{
    // Nothing for a source that is wrong or has a problem.
    std::optional<std::string> bytecode;
    // Why Luau must not run it.
    const char* problem = nullptr;
};

static CompiledConfiguration compileConfiguration(const char* source, size_t size)
{
    // The limit of that VM only counts once it has the bytecode. Loaded, small constants take about 16 times as much.
    constexpr size_t kMostBytecode = size_t(4) << 20;

    Luau::Allocator allocator;
    Luau::AstNameTable names(allocator);
    Luau::ParseResult result = Luau::Parser::parse(source, size, names, allocator);
    // After some errors there is no tree.
    if (result.root && findTooDeep(result.root))
        return {std::nullopt, "the syntax of a `.config.luau` is nested too deeply"};
    if (!result.errors.empty())
        return {};
    try
    {
        Luau::BytecodeBuilder bytecode;
        Luau::compileOrThrow(bytecode, result, names, Luau::CompileOptions{});
        if (bytecode.getBytecode().size() > kMostBytecode)
            return {std::nullopt, "a `.config.luau` is too large"};
        return {bytecode.getBytecode()};
    }
    catch (const Luau::CompileError&)
    {
        return {};
    }
}

// As `require` does it.
static void runConfiguration(
    const lute_ModuleFiles& files,
    const std::string& source,
    Luau::Config& result,
    const Luau::ConfigOptions::AliasOptions& aliases
)
{
    std::optional<std::string> bytecode = compileConfiguration(source.data(), source.size()).bytecode;
    if (!bytecode)
        return;

    Clock::time_point end;
    Luau::InterruptCallbacks callbacks;
    callbacks.initCallback = [&](lua_State* configuration)
    {
        end = Clock::now() + std::chrono::milliseconds(files.prepare_configuration(configuration, files.context));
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

// Lute's `LuteTypeCheckModuleResolver`.
struct ModuleFinder : Luau::FileResolver
{
    ModuleFinder(lua_State* L, const lute_ModuleFiles& files, const Deadline& deadline)
        : L(L)
        , files(files)
        , deadline(deadline)
    {
    }

    std::optional<Luau::SourceCode> readSource(const Luau::ModuleName& name) override
    {
        // The frontend finds all modules before it checks the first one, and would go on.
        if (deadline.hasPassed())
            return std::nullopt;
        bool isStdin = name == "-";
        std::optional<std::string> source;
        auto found = sources.find(name);
        if (isStdin)
        {
            files.push_input(L, files.context);
            source = popText(L);
        }
        else if (found != sources.end())
            source = found->second;
        else
            source = readFile(L, files, name);
        if (!source)
            return std::nullopt;
        // The frontend goes through the tree as soon as it has one, so this needs one of its own.
        Luau::Allocator allocator;
        Luau::AstNameTable names(allocator);
        Luau::ParseResult result = Luau::Parser::parse(source->data(), source->size(), names, allocator);
        // After some errors the parser gives up, and gives no tree. The frontend knows that.
        if (result.root)
            checkDepth(L, result.root);
        return Luau::SourceCode{std::move(*source), isStdin ? Luau::SourceCode::Script : Luau::SourceCode::Module};
    }

    std::optional<Luau::ModuleInfo> resolveModule(
        const Luau::ModuleInfo* script,
        Luau::AstExpr* required,
        const Luau::TypeCheckLimits&
    ) override
    {
        const Luau::AstExprConstantString* path = required->as<Luau::AstExprConstantString>();
        if (!path || deadline.hasPassed())
            return std::nullopt;
        std::string chunkname = script->name;
        if (chunkname.empty() || chunkname[0] != '@')
            chunkname = "@" + chunkname;

        std::string error;
        std::string requirePath(path->value.data, path->value.size);
        std::optional<std::string> name = findModule(
            L, files.init, files.context, std::move(requirePath), std::move(chunkname), files.has_bare_packages, files.has_schemes, error
        );
        if (name)
        {
            files.push_found(L, files.context);
            if (std::optional<std::string> source = popSource(L))
            {
                sources[*name] = std::move(*source);
                return Luau::ModuleInfo{std::move(*name)};
            }
            error = "failed to read source for '" + *name + "'";
        }
        fprintf(stderr, "Failed to resolve require: %s\n\n", error.c_str());
        return std::nullopt;
    }

private:
    lua_State* L;
    const lute_ModuleFiles& files;
    const Deadline& deadline;
    std::unordered_map<std::string, std::string> sources;
};

// Lute's `LuteConfigResolver`. The configurations of the folders around a module, each on top of the one around it. They can ask for
// strict types.
struct ConfigurationFiles : Luau::ConfigResolver
{
    ConfigurationFiles(lua_State* L, const lute_ModuleFiles& files, const Deadline& deadline)
        : L(L)
        , files(files)
        , deadline(deadline)
    {
        // Without a configuration, what a module returns has a type only as far as Luau can tell that without checking it.
        byDefault.mode = Luau::Mode::NoCheck;
    }

    const Luau::Config& getConfig(const Luau::ModuleName& name, const Luau::TypeCheckLimits&) const override
    {
        // From the outermost to the closest. These are parts of a text, such as nothing around `shop/pears.luau` but `shop` and an empty one.
        std::vector<std::string> folders;
        for (std::optional<std::string> folder = getParentPath(name); folder; folder = getParentPath(*folder))
            folders.push_back(*folder);

        const Luau::Config* around = &byDefault;
        for (auto folder = folders.rbegin(); folder != folders.rend(); ++folder)
        {
            auto found = configurations.find(*folder);
            if (found == configurations.end())
                found = configurations.emplace(*folder, read(*folder, *around)).first;
            around = &found->second;
        }
        return *around;
    }

private:
    Luau::Config read(const std::string& folder, Luau::Config result) const
    {
        if (deadline.hasPassed())
            return result;
        std::string json = joinPaths(folder, Luau::kConfigName);
        std::string luau = joinPaths(folder, Luau::kLuauConfigName);
        bool isJson = files.is_file(files.context, json.c_str());
        bool isLuau = files.is_file(files.context, luau.c_str());
        // With both, neither counts.
        if (isJson == isLuau)
            return result;
        const std::string& path = isJson ? json : luau;
        std::optional<std::string> contents = readFile(L, files, path);
        if (!contents)
            return result;
        // What comes before an error counts.
        Luau::ConfigOptions::AliasOptions aliases{path, true};
        if (isJson)
            Luau::parseConfig(*contents, result, Luau::ConfigOptions{false, aliases});
        else
            runConfiguration(files, *contents, result, aliases);
        return result;
    }

    lua_State* L;
    const lute_ModuleFiles& files;
    const Deadline& deadline;
    Luau::Config byDefault;
    // It does not move what is in it.
    mutable std::unordered_map<std::string, Luau::Config> configurations;
};

// Ends the checker at the deadline of the script. The checker has a time limit of its own, but that begins again with each module.
class CancellationAtDeadline
{
public:
    CancellationAtDeadline(const Deadline& deadline, std::shared_ptr<Luau::FrontendCancellationToken> token)
        : thread(
              [this, deadline, token = std::move(token)]
              {
                  std::unique_lock<std::mutex> lock(mutex);
                  if (!ended.wait_until(lock, deadline.end(), [this] { return hasEnded; }))
                      token->cancel();
              }
          )
    {
    }

    ~CancellationAtDeadline()
    {
        {
            std::lock_guard<std::mutex> lock(mutex);
            hasEnded = true;
        }
        ended.notify_one();
        thread.join();
    }

private:
    std::mutex mutex;
    std::condition_variable ended;
    bool hasEnded = false;
    // The last one, as it uses the others.
    std::thread thread;
};

static int typeOfModule(lua_State* L, const lute_ModuleFiles& files, double seconds)
{
    std::string path = luaL_checkstring(L, 1);

    Deadline deadline{Clock::now(), seconds};
    ModuleFinder moduleFinder(L, files, deadline);
    ConfigurationFiles configurationFiles(L, files, deadline);
    Luau::FrontendOptions options;
    options.retainFullTypeGraphs = true;
    std::optional<CancellationAtDeadline> cancellation;
    if (std::isfinite(seconds))
    {
        // Luau looks at it before each statement.
        options.cancellationToken = std::make_shared<Luau::FrontendCancellationToken>();
        cancellation.emplace(deadline, options.cancellationToken);
    }
    // The types that Lute 1.0.0 returns are those of the old solver.
    Luau::Frontend frontend(Luau::SolverMode::Old, &moduleFinder, &configurationFiles, options);
    Luau::registerBuiltinGlobals(frontend, frontend.globals);
    Luau::freeze(frontend.globals.globalTypes);

    frontend.check(path);

    if (deadline.hasPassed())
        lua_pushnil(L); // The script ends as soon as it goes on.
    else if (Luau::ModulePtr module = frontend.moduleResolver.getModule(path))
        writeTypes(L, module->returnType);
    else
        lua_pushnil(L);
    return 1;
}

} // namespace

// For `require` and `resolveModule`, where Luau's library runs configurations.
extern "C" const char* lute_configuration_problem(const char* source, size_t size)
{
    return compileConfiguration(source, size).problem;
}

// For a script to call with the path of a module. Leaves the types that it returns, or nil if there is no such module.
extern "C" int lute_type_of_module(lua_State* L, lute_ModuleFiles files, lute_NativeMemory memory, double seconds)
{
    return withNativeMemory(
        L,
        memory,
        [&files, seconds](lua_State* L)
        {
            return typeOfModule(L, files, seconds);
        }
    );
}
