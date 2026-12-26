// `compile` and `load` of `@lute/luau`. Also from `lute/luau/src/luau.cpp` of Lute 1.0.0, see the top of `syntax.cpp` for the
// license and the differences.

#include "Luau/Ast.h"
#include "Luau/BytecodeBuilder.h"
#include "Luau/Compiler.h"
#include "Luau/Location.h"
#include "Luau/ParseResult.h"
#include "Luau/Parser.h"

#include "lua.h"
#include "lualib.h"

#include "lute.h"
#include "lute_errors.h"
#include "native_memory.h"
#include "script_values.h"
#include "syntax_depth.h"

#include <climits>
#include <cstddef>
#include <cstring>
#include <string>
#include <string_view>

namespace
{

constexpr const char kCompileResultType[] = "CompileResult";

// The bytecode is in the memory of the VM, as the whole of a value of this type.
static std::string_view checkCompileResult(lua_State* L, int index)
{
    const char* bytecode = static_cast<const char*>(luaL_checkudata(L, index, kCompileResultType));
    return {bytecode, size_t(lua_objlen(L, index))};
}

static int indexCompileResult(lua_State* L)
{
    std::string_view bytecode = checkCompileResult(L, 1);
    if (std::string_view(luaL_checkstring(L, 2)) != "bytecode")
        return 0;
    lua_pushlstring(L, bytecode.data(), bytecode.size());
    return 1;
}

static void pushCompileResultMetatable(lua_State* L)
{
    pushMetatable(
        L,
        kCompileResultType,
        [](lua_State* L)
        {
            lua_pushstring(L, kCompileResultType);
            lua_setfield(L, -2, "__type");

            // Errors show this name, which is not quite that of the type in Lute 1.0.0.
            lua_pushcfunction(L, indexCompileResult, "CompilerResult.__index");
            lua_setfield(L, -2, "__index");
        }
    );
}

static int checkIntField(lua_State* L, int index, const char* name, int defaultValue)
{
    bool isNil = lua_getfield(L, index, name) == LUA_TNIL;
    int isNumber;
    double number = lua_tonumberx(L, -1, &isNumber);
    lua_pop(L, 1);

    if (isNil)
        return defaultValue;
    if (!isNumber)
        luaL_errorL(L, "Expected number for field \"%s\"", name);

    // C++ does not define what a number with no room in an `int` becomes. In Lute on x86-64 it is `INT_MIN`.
    bool hasRoom = number > double(INT_MIN) - 1 && number < double(INT_MAX) + 1;
    return hasRoom ? int(number) : INT_MIN;
}

// As `Luau::compile`, with a look at the tree before the compiler gets it.
static std::string compileToBytecode(lua_State* L, std::string_view source, const Luau::CompileOptions& options)
{
    auto errorAt = [](const Luau::Location& location, const std::string& message)
    {
        return Luau::BytecodeBuilder::getError(":" + std::to_string(location.begin.line + 1) + ": " + message);
    };

    Luau::Allocator allocator;
    Luau::AstNameTable names(allocator);
    Luau::ParseResult result = Luau::Parser::parse(source.data(), source.size(), names, allocator);
    if (!result.errors.empty())
    {
        const Luau::ParseError& error = result.errors.front();
        return errorAt(error.getLocation(), LuteErrors(source).text(error.getLocation(), error.what()));
    }
    checkDepth(L, result.root);

    try
    {
        Luau::BytecodeBuilder bytecode;
        Luau::compileOrThrow(bytecode, result, names, options);
        return bytecode.getBytecode();
    }
    catch (const Luau::CompileError& error)
    {
        return errorAt(error.getLocation(), error.what());
    }
}

static Luau::CompileOptions readOptions(lua_State* L)
{
    Luau::CompileOptions opts{};

    if (lua_type(L, 2) == LUA_TTABLE)
    {
        // As in Lute 1.0.0, also that a table without `coveragelevel` asks for some.
        opts.optimizationLevel = checkIntField(L, 2, "optimizationlevel", 1);
        opts.debugLevel = checkIntField(L, 2, "debuglevel", 1);
        opts.coverageLevel = checkIntField(L, 2, "coveragelevel", 1);
    }
    return opts;
}

static int compileAndPushResult(lua_State* L, const Luau::CompileOptions& opts)
{
    size_t size = 0;
    const char* source = luaL_checklstring(L, 1, &size);
    std::string bytecode = compileToBytecode(L, {source, size}, opts);

    memcpy(lua_newuserdata(L, bytecode.size()), bytecode.data(), bytecode.size());

    pushCompileResultMetatable(L);
    lua_setmetatable(L, -2);

    return 1;
}

} // namespace

extern "C"
{

int lute_compile(lua_State* L, lute_NativeMemory memory)
{
    // Before the options are read, so that of two wrong arguments the error is about this one, as in Lute.
    luaL_checkstring(L, 1);
    // Not in `withNativeMemory`: the metamethods of the options can run any script, also one that compiles something else, and what
    // that takes is not for this source.
    Luau::CompileOptions opts = readOptions(L);
    return withNativeMemory(
        L,
        memory,
        [&opts](lua_State* L)
        {
            return compileAndPushResult(L, opts);
        }
    );
}

int lute_load(lua_State* L)
{
    std::string_view bytecode = checkCompileResult(L, 1);
    const char* chunkname = luaL_checkstring(L, 2);
    int envIndex = lua_isnoneornil(L, 3) ? 0 : 3;
    if (envIndex)
        luaL_checktype(L, envIndex, LUA_TTABLE);

    if (luau_load(L, chunkname, bytecode.data(), bytecode.size(), envIndex) != 0)
        lua_error(L);

    return 1;
}

}
