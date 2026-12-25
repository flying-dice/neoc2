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

#include "script_values.h"
#include "syntax_depth.h"

#include <algorithm>
#include <cstddef>
#include <cstdlib>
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
    size_t size = 0;
    const char* name = luaL_checklstring(L, 2, &size);

    if (std::string_view(name, size) != "bytecode")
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

            lua_pushcfunction(L, indexCompileResult, "CompileResult.__index");
            lua_setfield(L, -2, "__index");
        }
    );
}

static int checkIntField(lua_State* L, int index, const char* name, int defaultValue)
{
    bool isNil = lua_getfield(L, index, name) == LUA_TNIL;

    int isNumber;
    int value = lua_tointegerx(L, -1, &isNumber);
    lua_pop(L, 1);

    if (isNil)
        return defaultValue;
    if (!isNumber)
        luaL_errorL(L, "Expected number for field \"%s\"", name);

    return value;
}

// With level 2, Luau copies functions into those that call them, which can make thousands of bytes from each one of a source.
constexpr int kMostOptimization = 1;

// Luau joins constant texts up to this length when it compiles, so a few bytes of a source can make that many.
constexpr size_t kLongestJoinedText = 4096;

// The text itself, and its copy in the bytecode, which grows to twice its size.
constexpr size_t kCopiesOfText = 3;

// Takes out what asks for level 2, and counts what can join texts.
struct PrepareCompile : Luau::AstVisitor
{
    size_t joins = 0;

    bool visit(Luau::AstExprFunction* node) override
    {
        Luau::AstArray<Luau::AstAttr*>& attributes = node->attributes;
        Luau::AstAttr** end = std::remove_if(
            attributes.data,
            attributes.data + attributes.size,
            [](const Luau::AstAttr* attribute)
            {
                return attribute->type == Luau::AstAttr::Type::Native;
            }
        );
        attributes.size = size_t(end - attributes.data);
        return true;
    }

    bool visit(Luau::AstExprBinary* node) override
    {
        joins += node->op == Luau::AstExprBinary::Concat;
        return true;
    }

    bool visit(Luau::AstExprInterpString* node) override
    {
        joins++;
        return true;
    }
};

// Keeps what the compiler can make of a source in proportion to it. Leaves a value on the stack, as `setMemoryAside` does.
static void limitOutput(lua_State* L, Luau::ParseResult& result)
{
    for (Luau::HotComment& comment : result.hotcomments)
    {
        constexpr std::string_view kOptimize = "optimize ";
        bool isOptimize = comment.content.compare(0, kOptimize.size(), kOptimize) == 0;
        if (comment.content == "native" || (isOptimize && atoi(comment.content.c_str() + kOptimize.size()) > kMostOptimization))
            comment.content = "optimize " + std::to_string(kMostOptimization);
    }

    PrepareCompile prepare;
    result.root->visit(&prepare);
    setMemoryAside(L, prepare.joins, kLongestJoinedText * kCopiesOfText);
}

// As `Luau::compile`, with a look at the tree before the compiler gets it.
static std::string compile(lua_State* L, const std::string& source, const Luau::CompileOptions& options)
{
    auto errorAt = [](const Luau::Location& location, const char* message)
    {
        return Luau::BytecodeBuilder::getError(":" + std::to_string(location.begin.line + 1) + ": " + message);
    };

    Luau::Allocator allocator;
    Luau::AstNameTable names(allocator);
    Luau::ParseResult result = Luau::Parser::parse(source.data(), source.size(), names, allocator);
    if (!result.errors.empty())
        return errorAt(result.errors.front().getLocation(), result.errors.front().what());
    checkDepth(L, result.root);
    limitOutput(L, result);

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

} // namespace

extern "C"
{

int lute_compile(lua_State* L)
{
    Luau::CompileOptions opts{};

    if (lua_type(L, 2) == LUA_TTABLE)
    {
        opts.optimizationLevel = std::min(checkIntField(L, 2, "optimizationlevel", 1), kMostOptimization);
        opts.debugLevel = checkIntField(L, 2, "debuglevel", 1);
        opts.coverageLevel = checkIntField(L, 2, "coveragelevel", 1);
    }

    // Only copied now, because a metamethod of the options can call this again.
    std::string source = checkSource(L, 1);
    std::string bytecode = compile(L, source, opts);

    memcpy(lua_newuserdata(L, bytecode.size()), bytecode.data(), bytecode.size());

    pushCompileResultMetatable(L);
    lua_setmetatable(L, -2);

    return 1;
}

int lute_load(lua_State* L)
{
    std::string_view bytecode = checkCompileResult(L, 1);
    size_t size = 0;
    const char* chunkname = luaL_checklstring(L, 2, &size);
    if (memchr(chunkname, 0, size))
        luaL_argerror(L, 2, "a name cannot have a zero byte");
    int envIndex = lua_isnoneornil(L, 3) ? 0 : 3;
    if (envIndex)
        luaL_checktype(L, envIndex, LUA_TTABLE);
    else
        // Luau may keep what is in a global, or call its own function of that name, as long as only one compiled source
        // uses the globals. It cannot see in one that the other replaces them.
        lua_setsafeenv(L, LUA_GLOBALSINDEX, false);

    if (luau_load(L, chunkname, bytecode.data(), bytecode.size(), envIndex) != 0)
        lua_error(L);

    return 1;
}

}
