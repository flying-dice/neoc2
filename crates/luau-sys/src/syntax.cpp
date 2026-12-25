// What `@lute/luau` needs of Luau's parser and compiler, in the shape that Lute 1.0.0 gives it.
//
// This is `lute/luau/src/luau.cpp` of https://github.com/luau-lang/lute at version 1.0.0, under the MIT license, see
// `vendor/lute/LICENSE`. Lute has it for Luau 0.716, and it does not compile with ours. So this copy differs where
// that is so, and in these points:
//
// - What Lute 1.0.0 has no shape for, such as syntax that Luau has got since, is an error. See `refuse`.
// - `typeofModule` is in `types.cpp`, and `resolveModule` in Rust.
// - The functions need no setup: each metatable is made when it is first used.
// - Compiled bytecode is in the memory of the VM. While a source is in use, the VM also counts what its tree takes.
// - A source or a name with a zero byte is an error, and so is a place in a span that is no whole number.
// - Syntax that is nested too deeply is an error, see `syntax_depth.h`.
// - A script that replaces a global after `load` also replaces it for what was loaded. See `load_luau`.
//
// Everything else is as in Lute, so that the two can be compared, and so that a script gets the same tree from both. That
// goes for odd locations too: the one of a text in quotes ends as if the quotes were not there.

#include "Luau/Ast.h"
#include "Luau/Common.h"
#include "Luau/BytecodeBuilder.h"
#include "Luau/Compiler.h"
#include "Luau/Cst.h"
#include "Luau/Location.h"
#include "Luau/ParseOptions.h"
#include "Luau/ParseResult.h"
#include "Luau/Parser.h"

#include "lua.h"
#include "lualib.h"

#include "syntax_depth.h"
#include "syntax_tokens.h"

#include <cstddef>
#include <cstring>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace
{

constexpr const char kCompileResultType[] = "CompileResult";
constexpr const char kSpanCreateName[] = "span.create";

// Freezes the table on top of the stack and all that are in it. With a list of what is left to freeze and not by calling
// itself, because the locals that have shadowed each other are a chain of any length.
static void deepFreeze(lua_State* L)
{
    lua_rawcheckstack(L, 4);
    lua_newtable(L);
    int left = lua_gettop(L);
    lua_pushvalue(L, left - 1);
    lua_rawseti(L, left, 1);

    for (int count = 1; count > 0;)
    {
        lua_rawgeti(L, left, count--);
        lua_setreadonly(L, -1, 1);
        lua_pushnil(L);
        while (lua_next(L, -2) != 0)
        {
            // A frozen one was here before: a local is in the tree once for each place that names it.
            if (lua_istable(L, -1) && !lua_getreadonly(L, -1))
                lua_rawseti(L, left, ++count);
            else
                lua_pop(L, 1);
        }
        lua_pop(L, 1);
    }
    lua_pop(L, 1);
}

struct SourceResult
{
    std::unique_ptr<Luau::Allocator> allocator;
    std::unique_ptr<Luau::AstNameTable> names;

    Luau::ParseResult parseResult;
};

// The tree of a source and what else Luau makes of it are not in the memory of the VM. So the VM sets as much aside, and a
// limit on its memory counts for them too. Nothing uses this memory, so most systems only give its addresses.
static void setMemoryAside(lua_State* L, size_t sourceSize)
{
    // Nothing that we have found needs more: `{a'',a'',` takes 120.
    constexpr size_t kPerByte = 128;
    // Luau has no larger values.
    constexpr size_t kLargest = size_t(1) << 30;

    lua_rawcheckstack(L, 2);
    lua_createtable(L, 0, 0);
    int count = 0;
    for (size_t left = sourceSize; left > 0;)
    {
        size_t part = std::min(left, kLargest / kPerByte);
        lua_newuserdata(L, part * kPerByte);
        lua_rawseti(L, -2, ++count);
        left -= part;
    }
}

// Leaves a value on the stack, which must stay there as long as anything made of the source is in use.
static std::string checkSource(lua_State* L, int index)
{
    size_t size = 0;
    const char* source = luaL_checklstring(L, index, &size);
    // Luau's parser takes one for the end, so what is behind it would get lost.
    if (memchr(source, 0, size))
        luaL_argerror(L, index, "a source cannot have a zero byte");
    setMemoryAside(L, size);
    return std::string(source, size);
}

static Luau::ParseOptions parseOptions()
{
    Luau::ParseOptions options;
    options.captureComments = true;
    options.allowDeclarationSyntax = false;
    options.storeCstData = true;
    return options;
}

static SourceResult parse(std::string& source)
{
    auto allocator = std::make_unique<Luau::Allocator>();
    auto names = std::make_unique<Luau::AstNameTable>(*allocator);

    auto parseResult = Luau::Parser::parse(source.data(), source.size(), *names, *allocator, parseOptions());

    return SourceResult{std::move(allocator), std::move(names), std::move(parseResult)};
}

struct ExprResult
{
    std::unique_ptr<Luau::Allocator> allocator;
    std::unique_ptr<Luau::AstNameTable> names;

    Luau::ParseNodeResult<Luau::AstExpr> parseResult;
};

static ExprResult parseExpr(std::string& source)
{
    auto allocator = std::make_unique<Luau::Allocator>();
    auto names = std::make_unique<Luau::AstNameTable>(*allocator);

    auto parseResult = Luau::Parser::parseExpr(source.data(), source.size(), *names, *allocator, parseOptions());

    return ExprResult{std::move(allocator), std::move(names), std::move(parseResult)};
}

static int createSpan(lua_State* L)
{
    int argumentCount = lua_gettop(L);
    if (argumentCount != 1)
        luaL_error(L, "%s: expected 1 argument, but got %d", kSpanCreateName, argumentCount);

    lua_checkstack(L, 2);

    // check that the argument is compliant with the span interface!
    pushSpan(L, checkSpan(L, 1));

    return 1;
}
struct AstSerialize final : TokenSerialize
{
    using TokenSerialize::TokenSerialize;
    using TokenSerialize::serialize;

    void serialize(Luau::AstLocal* local, bool createToken = true, std::optional<Luau::Position> colonPosition = std::nullopt)
    {
        lua_rawcheckstack(L, 2);

        lua_pushlightuserdata(L, local);
        lua_gettable(L, localTableIndex);

        if (lua_isnil(L, -1))
        {
            lua_pop(L, 1);
            lua_createtable(L, 0, 6);

            lua_pushlstring(L, "local", 5);
            lua_setfield(L, -2, "kind");

            withLocation(local->location);

            // set up reference for this local into the local table
            lua_pushlightuserdata(L, local);
            lua_pushvalue(L, -2);
            lua_settable(L, localTableIndex);

            if (createToken)
            {
                serializeToken(local->location.begin, local->name.value);
                lua_setfield(L, -2, "name");

                if (local->annotation)
                {
                    LUAU_ASSERT(colonPosition);
                    serializeToken(*colonPosition, ":");
                }
                else
                    lua_pushnil(L);
                lua_setfield(L, -2, "colon");

                if (local->annotation)
                    local->annotation->visit(this);
                else
                    lua_pushnil(L);

                lua_setfield(L, -2, "annotation");
            }

            if (local->shadow)
                serialize(local->shadow);
            else
                lua_pushnil(L);
            lua_setfield(L, -2, "shadows");
        }
    }

    void serialize(Luau::AstExprTable::Item& item, Luau::CstExprTable::Item* cstNode)
    {
        LUAU_ASSERT(cstNode);

        lua_rawcheckstack(L, 2);


        if (item.kind == Luau::AstExprTable::Item::Kind::List)
        {
            lua_createtable(L, 0, 5);
            lua_pushstring(L, "list");
            lua_setfield(L, -2, "kind");

            lua_pushboolean(L, 1);
            lua_setfield(L, -2, "isTableItem");

            withLocation(Luau::Location{item.value->location.begin, item.value->location.end});

            item.value->visit(this);
            lua_setfield(L, -2, "value");
        }
        else if (item.kind == Luau::AstExprTable::Item::Kind::Record)
        {
            lua_createtable(L, 0, 7);
            lua_pushstring(L, "record");
            lua_setfield(L, -2, "kind");

            lua_pushboolean(L, 1);
            lua_setfield(L, -2, "isTableItem");

            withLocation(Luau::Location{item.key->location.begin, item.value->location.end});

            const auto& value = item.key->as<Luau::AstExprConstantString>()->value;
            serializeToken(item.key->location.begin, std::string(value.data, value.size).data());
            lua_setfield(L, -2, "key");

            LUAU_ASSERT(cstNode->equalsPosition.hasValue());
            serializeToken(cstNode->equalsPosition, "=");
            lua_setfield(L, -2, "equals");

            item.value->visit(this);
            lua_setfield(L, -2, "value");
        }
        else if (item.kind == Luau::AstExprTable::Item::Kind::General)
        {
            lua_createtable(L, 0, 9);
            lua_pushstring(L, "general");
            lua_setfield(L, -2, "kind");

            lua_pushboolean(L, 1);
            lua_setfield(L, -2, "isTableItem");

            LUAU_ASSERT(cstNode->indexerOpenPosition.hasValue());
            withLocation(Luau::Location{cstNode->indexerOpenPosition, item.value->location.end});

            serializeToken(cstNode->indexerOpenPosition, "[");
            lua_setfield(L, -2, "indexerOpen");

            item.key->visit(this);
            lua_setfield(L, -2, "key");

            LUAU_ASSERT(cstNode->indexerClosePosition.hasValue());
            serializeToken(cstNode->indexerClosePosition, "]");
            lua_setfield(L, -2, "indexerClose");

            LUAU_ASSERT(cstNode->equalsPosition.hasValue());
            serializeToken(cstNode->equalsPosition, "=");
            lua_setfield(L, -2, "equals");

            item.value->visit(this);
            lua_setfield(L, -2, "value");
        }

        if (cstNode->separator != Luau::CstExprTable::Separator::Missing)
            serializeToken(cstNode->separatorPosition, cstNode->separator == Luau::CstExprTable::Separator::Comma ? "," : ";");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "separator");
    }

    void serializeExprs(Luau::AstArray<Luau::AstExpr*>& exprs)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, exprs.size, 0);

        for (size_t i = 0; i < exprs.size; i++)
        {
            exprs.data[i]->visit(this);
            lua_rawseti(L, -2, i + 1);
        }
    }

    void serializeStats(Luau::AstArray<Luau::AstStat*>& stats)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, stats.size, 0);

        for (size_t i = 0; i < stats.size; i++)
        {
            stats.data[i]->visit(this);
            lua_rawseti(L, -2, i + 1);
        }
    }

    void serializeAttributes(Luau::AstArray<Luau::AstAttr*>& attrs)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, attrs.size, 0);

        for (size_t i = 0; i < attrs.size; i++)
        {
            serializeAttribute(attrs.data[i]);
            lua_rawseti(L, -2, i + 1);
        }
    }

    // `serializeNode` gets the place of a node, and leaves its table on the stack.
    template<typename F>
    void serializeSeparated(size_t size, Luau::AstArray<Luau::Position> separators, const char* separatorText, F serializeNode)
    {
        lua_rawcheckstack(L, 3);
        lua_createtable(L, size, 0);

        for (size_t i = 0; i < size; i++)
        {
            lua_createtable(L, 0, 2);

            serializeNode(i);
            lua_setfield(L, -2, "node");

            if (i < separators.size)
                serializeToken(separators.data[i], separatorText);
            else
                lua_pushnil(L);
            lua_setfield(L, -2, "separator");

            lua_rawseti(L, -2, i + 1);
        }
    }

    template<typename T>
    void serializePunctuated(Luau::AstArray<T> nodes, Luau::AstArray<Luau::Position> separators, const char* separatorText)
    {
        serializeSeparated(nodes.size, separators, separatorText, [&](size_t i) { nodes.data[i]->visit(this); });
    }

    void serializePunctuated(Luau::AstArray<Luau::AstTypeOrPack> nodes, Luau::AstArray<Luau::Position> separators, const char* separatorText)
    {
        serializeSeparated(
            nodes.size,
            separators,
            separatorText,
            [&](size_t i)
            {
                if (nodes.data[i].type)
                    nodes.data[i].type->visit(this);
                else
                    nodes.data[i].typePack->visit(this);
            }
        );
    }

    void serializePunctuated(
        Luau::AstArray<Luau::AstLocal*> nodes,
        Luau::AstArray<Luau::Position> separators,
        const char* separatorText,
        Luau::AstArray<Luau::Position> colonPositions
    )
    {
        serializeSeparated(
            nodes.size,
            separators,
            separatorText,
            [&](size_t i)
            { serialize(nodes.data[i], /* createToken=*/true, colonPositions.size > i ? std::make_optional(colonPositions.data[i]) : std::nullopt); }
        );
    }

    void serializeAttribute(Luau::AstAttr* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize); // location, kind, token

        serializeToken(node->location.begin, ("@" + std::string(node->name.value)).c_str());
        lua_setfield(L, -2, "token");

        lua_pushstring(L, "attribute");
        lua_setfield(L, -2, "kind");

        withLocation(node->location);
    }

    void serializeEof(Luau::Position eofPosition)
    {
        serializeToken(eofPosition, "");

        lua_pushstring(L, "eof");
        lua_setfield(L, -2, "tag");
    }

    void serialize(Luau::AstExprGroup* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 4);

        serializeNodePreamble(node, "group", "expr");

        serializeToken(node->location.begin, "(");
        lua_setfield(L, -2, "openParens");

        node->expr->visit(this);
        lua_setfield(L, -2, "expression");

        serializeToken(Luau::Position{node->location.end.line, node->location.end.column - 1}, ")");
        lua_setfield(L, -2, "closeParens");
    }

    void serialize(Luau::AstExprConstantNil* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 1);

        serializeNodePreamble(node, "nil", "expr");

        serializeToken(node->location.begin, "nil");
        lua_setfield(L, -2, "token");
    }

    void serialize(Luau::AstExprConstantBool* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 2);

        serializeNodePreamble(node, "boolean", "expr");

        lua_pushboolean(L, node->value);
        lua_setfield(L, -2, "value");

        serializeToken(node->location.begin, node->value ? "true" : "false");
        lua_setfield(L, -2, "token");
    }

    void serialize(Luau::AstExprConstantNumber* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 2);

        const auto cstNode = lookupCstNode<Luau::CstExprConstantNumber>(node);

        serializeNodePreamble(node, "number", "expr");

        lua_pushnumber(L, node->value);
        lua_setfield(L, -2, "value");

        serializeToken(node->location.begin, cstNode->value.data);
        lua_setfield(L, -2, "token");
    }

    void serialize(Luau::AstExprConstantString* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 3);

        const auto cstNode = lookupCstNode<Luau::CstExprConstantString>(node);
        serializeNodePreamble(node, "string", "expr");

        switch (cstNode->quoteStyle)
        {
        case Luau::CstExprConstantString::QuoteStyle::QuotedSingle:
            lua_pushstring(L, "single");
            break;
        case Luau::CstExprConstantString::QuoteStyle::QuotedDouble:
            lua_pushstring(L, "double");
            break;
        case Luau::CstExprConstantString::QuoteStyle::QuotedRaw:
            lua_pushstring(L, "block");
            break;
        case Luau::CstExprConstantString::QuoteStyle::QuotedInterp:
            lua_pushstring(L, "interp");
            break;
        }
        lua_setfield(L, -2, "quoteStyle");

        lua_pushnumber(L, cstNode->blockDepth);
        lua_setfield(L, -2, "blockDepth");

        serializeUncheckedToken(node->location.begin, cstNode->sourceString.data);
        lua_setfield(L, -2, "token");

        // Unlike normal tokens, string content contains quotation marks that were not included during advancement
        // For simplicity, lets set the current position manually
        LUAU_ASSERT(currentPosition <= node->location.end);
        currentPosition = node->location.end;
    }

    void serialize(Luau::AstExprLocal* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 3);

        serializeNodePreamble(node, "local", "expr");

        serializeToken(node->location.begin, node->local->name.value);
        lua_setfield(L, -2, "token");
        serialize(node->local);
        lua_setfield(L, -2, "local");

        lua_pushboolean(L, node->upvalue);
        lua_setfield(L, -2, "upvalue");
    }

    void serialize(Luau::AstExprGlobal* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 1);

        serializeNodePreamble(node, "global", "expr");

        serializeToken(node->location.begin, node->name.value);
        lua_setfield(L, -2, "name");
    }

    void serialize(Luau::AstExprVarargs* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 1);

        serializeNodePreamble(node, "vararg", "expr");

        serializeToken(node->location.begin, "...");
        lua_setfield(L, -2, "token");
    }

    void serialize(Luau::AstExprCall* node)
    {
        const auto cstNode = lookupCstNode<Luau::CstExprCall>(node);

        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 6);

        serializeNodePreamble(node, "call", "expr");

        node->func->visit(this);
        lua_setfield(L, -2, "func");

        if (cstNode->openParens.hasValue())
            serializeToken(cstNode->openParens, "(");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "openParens");

        serializePunctuated(node->args, cstNode->commaPositions, ",");
        lua_setfield(L, -2, "arguments");

        lua_pushboolean(L, node->self);
        lua_setfield(L, -2, "self");

        serialize(node->argLocation);
        lua_setfield(L, -2, "argLocation");

        if (cstNode->closeParens.hasValue())
            serializeToken(cstNode->closeParens, ")");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "closeParens");
    }

    void serialize(Luau::AstExprInstantiate* node)
    {
        const auto& cstNode = lookupCstNode<Luau::CstExprExplicitTypeInstantiation>(node)->instantiation;

        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 6);

        serializeNodePreamble(node, "instantiate", "expr");

        node->expr->visit(this);
        lua_setfield(L, -2, "expr");

        serializeToken(cstNode.leftArrow1Position, "<");
        lua_setfield(L, -2, "leftArrow1");

        serializeToken(cstNode.leftArrow2Position, "<");
        lua_setfield(L, -2, "leftArrow2");

        serializePunctuated(node->typeArguments, cstNode.commaPositions, ",");
        lua_setfield(L, -2, "typeArguments");

        serializeToken(cstNode.rightArrow1Position, ">");
        lua_setfield(L, -2, "rightArrow1");

        serializeToken(cstNode.rightArrow2Position, ">");
        lua_setfield(L, -2, "rightArrow2");
    }

    void serialize(Luau::AstExprIndexName* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 4);

        serializeNodePreamble(node, "indexname", "expr");

        node->expr->visit(this);
        lua_setfield(L, -2, "expression");

        serializeToken(node->opPosition, std::string(1, node->op).data());
        lua_setfield(L, -2, "accessor");

        serializeToken(node->indexLocation.begin, node->index.value);
        lua_setfield(L, -2, "index");
        serialize(node->indexLocation);
        lua_setfield(L, -2, "indexLocation");
    }

    void serialize(Luau::AstExprIndexExpr* node)
    {
        const auto cstNode = lookupCstNode<Luau::CstExprIndexExpr>(node);

        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 4);

        serializeNodePreamble(node, "index", "expr");

        node->expr->visit(this);
        lua_setfield(L, -2, "expression");

        serializeToken(cstNode->openBracketPosition, "[");
        lua_setfield(L, -2, "openBrackets");

        node->index->visit(this);
        lua_setfield(L, -2, "index");

        serializeToken(cstNode->closeBracketPosition, "]");
        lua_setfield(L, -2, "closeBrackets");
    }

    enum FunctionSerializationState
    {
        AttributesAndFunctionKeywordSerialized,
        FunctionKeywordSerialized,
        NothingSerialized
    };

    // Serialization needs to happen in program-lexical order, so attributes and function keyword might have been serialized already
    void serialize(Luau::AstExprFunction* node, FunctionSerializationState state = NothingSerialized)
    {
        lua_rawcheckstack(L, 3);
        lua_createtable(L, 0, preambleSize + 17);

        serializeNodePreamble(node, "function", "expr");

        const auto cstNode = lookupCstNode<Luau::CstExprFunction>(node);

        switch (state)
        {
        case AttributesAndFunctionKeywordSerialized:
            // Attributes and function keyword are on the stack, so we just need to set them in the function expr table
            // This is only called from serialize AstStatFunction or AstStatLocalFunction, so we assume the stack has the following structure:
            // -3: attributes
            // -2: functionKeyword
            // -1: function expr table (created above)
            lua_insert(L, -3);
            lua_setfield(L, -3, "functionKeyword");
            lua_setfield(L, -2, "attributes");
            break;
        case FunctionKeywordSerialized:
            // Function keyword is on the stack, so we just need to set it in the function expr table
            // This is only called from serialize AstStatTypeFunction, so we assume the stack has the following structure:
            // -2: functionKeyword
            // -1: function expr table (created above)
            lua_insert(L, -2);
            lua_setfield(L, -2, "functionKeyword");

            lua_newtable(L);
            lua_setfield(L, -2, "attributes");
            break;
        case NothingSerialized:
            serializeAttributes(node->attributes);
            lua_setfield(L, -2, "attributes");

            serializeToken(cstNode->functionKeywordPosition, "function");
            lua_setfield(L, -2, "functionKeyword");
            break;
        }

        if (node->generics.size > 0 || node->genericPacks.size > 0)
        {
            serializeToken(cstNode->openGenericsPosition, "<");
            lua_setfield(L, -2, "openGenerics");

            auto commas = cstNode->genericsCommaPositions;
            serializePunctuated(node->generics, commas, ",");
            lua_setfield(L, -2, "generics");

            serializePunctuated(node->genericPacks, splitArray(commas, node->generics.size), ",");
            lua_setfield(L, -2, "genericPacks");

            serializeToken(cstNode->closeGenericsPosition, ">");
            lua_setfield(L, -2, "closeGenerics");
        }

        if (node->self)
            serialize(node->self, /* createToken= */ false);
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "self");

        if (node->argLocation)
        {
            serializeToken(node->argLocation->begin, "(");
            lua_setfield(L, -2, "openParens");
        }

        serializePunctuated(node->args, cstNode->argsCommaPositions, ",", cstNode->argsAnnotationColonPositions);
        lua_setfield(L, -2, "parameters");

        if (node->vararg)
            serializeToken(node->varargLocation.begin, "...");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "vararg");

        if (node->varargAnnotation)
            serializeToken(cstNode->varargAnnotationColonPosition, ":");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "varargColon");

        if (node->varargAnnotation)
        {
            if (auto variadic = node->varargAnnotation->as<Luau::AstTypePackVariadic>())
                serializeTypePack(variadic, true);
            else
                node->varargAnnotation->visit(this);
        }
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "varargAnnotation");

        if (node->argLocation)
        {
            serializeToken(Luau::Position{node->argLocation->end.line, node->argLocation->end.column - 1}, ")");
            lua_setfield(L, -2, "closeParens");
        }

        if (node->returnAnnotation)
            serializeToken(cstNode->returnSpecifierPosition, ":");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "returnSpecifier");

        if (node->returnAnnotation)
            serializeReturnTypes(node->returnAnnotation);
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "returnAnnotation");

        node->body->visit(this);
        lua_setfield(L, -2, "body");

        serializeToken(node->body->location.end, "end");
        lua_setfield(L, -2, "endKeyword");
    }

    void serialize(Luau::AstExprTable* node)
    {
        const auto cstNode = lookupCstNode<Luau::CstExprTable>(node);

        lua_rawcheckstack(L, 3);
        lua_createtable(L, 0, preambleSize + 3);

        serializeNodePreamble(node, "table", "expr");

        serializeToken(node->location.begin, "{");
        lua_setfield(L, -2, "openBrace");

        lua_createtable(L, node->items.size, 0);
        for (size_t i = 0; i < node->items.size; i++)
        {
            serialize(node->items.data[i], &cstNode->items.data[i]);
            lua_rawseti(L, -2, i + 1);
        }
        lua_setfield(L, -2, "entries");

        serializeToken(Luau::Position{node->location.end.line, node->location.end.column - 1}, "}");
        lua_setfield(L, -2, "closeBrace");
    }

    void serialize(Luau::AstExprUnary* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 2);

        serializeNodePreamble(node, "unary", "expr");

        const auto cstNode = lookupCstNode<Luau::CstExprOp>(node);
        serializeToken(cstNode->opPosition, toString(node->op).data());
        lua_setfield(L, -2, "operator");

        node->expr->visit(this);
        lua_setfield(L, -2, "operand");
    }

    void serialize(Luau::AstExprBinary* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 3);

        serializeNodePreamble(node, "binary", "expr");

        node->left->visit(this);
        lua_setfield(L, -2, "lhsOperand");

        const auto cstNode = lookupCstNode<Luau::CstExprOp>(node);
        serializeToken(cstNode->opPosition, Luau::toString(node->op).data());
        lua_setfield(L, -2, "operator");

        node->right->visit(this);
        lua_setfield(L, -2, "rhsOperand");
    }

    void serialize(Luau::AstExprTypeAssertion* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 3);

        serializeNodePreamble(node, "cast", "expr");

        node->expr->visit(this);
        lua_setfield(L, -2, "operand");

        const auto cstNode = lookupCstNode<Luau::CstExprTypeAssertion>(node);
        serializeToken(cstNode->opPosition, "::");
        lua_setfield(L, -2, "operator");

        node->annotation->visit(this);
        lua_setfield(L, -2, "annotation");
    }

    void serialize(Luau::AstExprIfElse* node)
    {
        auto cstNode = lookupCstNode<Luau::CstExprIfElse>(node);

        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 7);

        serializeNodePreamble(node, "conditional", "expr");

        serializeToken(node->location.begin, "if");
        lua_setfield(L, -2, "ifKeyword");

        node->condition->visit(this);
        lua_setfield(L, -2, "condition");

        if (node->hasThen)
        {
            serializeToken(cstNode->thenPosition, "then");
            lua_setfield(L, -2, "thenKeyword");

            node->trueExpr->visit(this);
        }
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "thenExpr");

        lua_createtable(L, 0, preambleSize + 4);
        int i = 0;
        while (node->hasElse && node->falseExpr->is<Luau::AstExprIfElse>() && cstNode->isElseIf)
        {
            lua_createtable(L, 0, 4);

            node = node->falseExpr->as<Luau::AstExprIfElse>();
            cstNode = lookupCstNode<Luau::CstExprIfElse>(node);

            serializeToken(node->location.begin, "elseif");
            lua_setfield(L, -2, "elseIfKeyword");

            node->condition->visit(this);
            lua_setfield(L, -2, "condition");

            if (node->hasThen)
            {
                serializeToken(cstNode->thenPosition, "then");
                lua_setfield(L, -2, "thenKeyword");
                node->trueExpr->visit(this);
            }
            else
                lua_pushnil(L);
            lua_setfield(L, -2, "thenExpr");

            lua_rawseti(L, -2, i + 1);
            i++;
        }
        lua_setfield(L, -2, "elseifs");

        if (node->hasElse)
        {
            serializeToken(cstNode->elsePosition, "else");
            lua_setfield(L, -2, "elseKeyword");
            node->falseExpr->visit(this);
        }
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "elseExpr");
    }

    void serialize(Luau::AstExprInterpString* node)
    {
        const auto cstNode = lookupCstNode<Luau::CstExprInterpString>(node);

        lua_rawcheckstack(L, 3);
        lua_createtable(L, 0, preambleSize + 2);

        serializeNodePreamble(node, "interpolatedstring", "expr");

        lua_createtable(L, node->strings.size, 0);
        lua_createtable(L, node->expressions.size, 0);

        for (size_t i = 0; i < node->strings.size; i++)
        {
            auto position = i > 0 ? cstNode->stringPositions.data[i] : node->location.begin;
            serializeUncheckedToken(position, std::string(cstNode->sourceStrings.data[i].data, cstNode->sourceStrings.data[i].size).data());
            lua_rawseti(L, -3, i + 1);

            // Unlike normal tokens, interpolated string parts contain extra characters (`, } or {) that were not included during advancement
            // For simplicity, lets set the current position manually. We don't have an end position for these parts, so we must compute
            // If string part was single line, end position = current position + 2 (start and end character)
            // If string parts was multi line, end position = current position + 1 (just end character)
            if (position.line == currentPosition.line)
                currentPosition.column += 2;
            else
                currentPosition.column += 1;

            if (i < node->expressions.size)
            {
                node->expressions.data[i]->visit(this);
                lua_rawseti(L, -2, i + 1);
            }
        }
        lua_setfield(L, -3, "expressions");
        lua_setfield(L, -2, "strings");
    }

    void serialize(Luau::AstExprError* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 2);

        serializeNodePreamble(node, "error", "expr");

        serializeExprs(node->expressions);
        lua_setfield(L, -2, "expressions");

        // TODO: messageIndex reference
    }

    void serializeStat(Luau::AstStatBlock* node)
    {
        const auto cstNode = cstNodeMap.find(node);
        const Luau::CstStatDo* cstDo = cstNode ? (*cstNode)->as<Luau::CstStatDo>() : nullptr;

        if (cstDo)
        {
            lua_rawcheckstack(L, 3);
            lua_createtable(L, 0, preambleSize + 3);

            serializeNodePreamble(node, "do", "stat");

            serializeToken(node->location.begin, "do");
            lua_setfield(L, -2, "doKeyword");

            // In lieu of a C++ AstStatBlock object to recurse on, manually construct a Luau AstStatBlock table
            lua_createtable(L, 0, preambleSize + 1);

            lua_pushstring(L, "block");
            lua_setfield(L, -2, "tag");

            lua_pushstring(L, "stat");
            lua_setfield(L, -2, "kind");

            Luau::Location blockLocation;
            if (node->body.size > 0)
            {
                blockLocation.begin = node->body.data[0]->location.begin;
                blockLocation.end = node->body.data[node->body.size - 1]->location.end;
            }
            else
                blockLocation = node->location;

            withLocation(blockLocation);

            serializeStats(node->body);
            lua_setfield(L, -2, "statements");

            lua_setfield(L, -2, "body");

            serializeToken(cstDo->endPosition, "end");
            lua_setfield(L, -2, "endKeyword");
        }
        else
        {
            lua_rawcheckstack(L, 2);
            lua_createtable(L, 0, preambleSize + 1);

            serializeNodePreamble(node, "block", "stat");

            serializeStats(node->body);
            lua_setfield(L, -2, "statements");
        }
    }

    void serializeStat(Luau::AstStatIf* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 8);

        serializeNodePreamble(node, "conditional", "stat");

        serializeToken(node->location.begin, "if");
        lua_setfield(L, -2, "ifKeyword");

        node->condition->visit(this);
        lua_setfield(L, -2, "condition");

        serializeToken(node->thenLocation->begin, "then");
        lua_setfield(L, -2, "thenKeyword");

        node->thenbody->visit(this);
        lua_setfield(L, -2, "thenBlock");

        lua_createtable(L, 0, 0);
        int i = 0;
        while (node->elsebody && node->elsebody->is<Luau::AstStatIf>())
        {
            lua_createtable(L, 0, 4);

            auto elseif = node->elsebody->as<Luau::AstStatIf>();
            serializeToken(elseif->location.begin, "elseif");
            lua_setfield(L, -2, "elseIfKeyword");

            elseif->condition->visit(this);
            lua_setfield(L, -2, "condition");

            serializeToken(elseif->thenLocation->begin, "then");
            lua_setfield(L, -2, "thenKeyword");

            elseif->thenbody->visit(this);
            lua_setfield(L, -2, "thenBlock");

            lua_rawseti(L, -2, i + 1);
            node = elseif;
            i++;
        }
        lua_setfield(L, -2, "elseifs");

        if (node->elsebody)
        {
            LUAU_ASSERT(node->elseLocation);
            serializeToken(node->elseLocation->begin, "else");
            lua_setfield(L, -2, "elseKeyword");

            node->elsebody->visit(this);
            lua_setfield(L, -2, "elseBlock");

            serializeToken(node->elsebody->location.end, "end");
            lua_setfield(L, -2, "endKeyword");
        }
        else
        {
            lua_pushnil(L);
            lua_setfield(L, -2, "elseKeyword");

            lua_pushnil(L);
            lua_setfield(L, -2, "elseBlock");

            serializeToken(node->thenbody->location.end, "end");
            lua_setfield(L, -2, "endKeyword");
        }
    }

    void serializeStat(Luau::AstStatWhile* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 5);

        serializeNodePreamble(node, "while", "stat");

        serializeToken(node->location.begin, "while");
        lua_setfield(L, -2, "whileKeyword");

        node->condition->visit(this);
        lua_setfield(L, -2, "condition");

        if (node->hasDo)
            serializeToken(node->doLocation.begin, "do");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "doKeyword");

        node->body->visit(this);
        lua_setfield(L, -2, "body");

        serializeToken(node->body->location.end, "end");
        lua_setfield(L, -2, "endKeyword");
    }

    void serializeStat(Luau::AstStatRepeat* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 4);

        serializeNodePreamble(node, "repeat", "stat");

        serializeToken(node->location.begin, "repeat");
        lua_setfield(L, -2, "repeatKeyword");

        node->body->visit(this);
        lua_setfield(L, -2, "body");

        auto cstNode = lookupCstNode<Luau::CstStatRepeat>(node);
        serializeToken(cstNode->untilPosition, "until");
        lua_setfield(L, -2, "untilKeyword");

        node->condition->visit(this);
        lua_setfield(L, -2, "condition");
    }

    void serializeStat(Luau::AstStatBreak* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 1);

        serializeNodePreamble(node, "break", "stat");

        serializeToken(node->location.begin, "break");
        lua_setfield(L, -2, "token");
    }

    void serializeStat(Luau::AstStatContinue* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 1);

        serializeNodePreamble(node, "continue", "stat");

        serializeToken(node->location.begin, "continue");
        lua_setfield(L, -2, "token");
    }

    void serializeStat(Luau::AstStatReturn* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 2);

        serializeNodePreamble(node, "return", "stat");

        serializeToken(node->location.begin, "return");
        lua_setfield(L, -2, "returnKeyword");

        const auto cstNode = lookupCstNode<Luau::CstStatReturn>(node);
        serializePunctuated(node->list, cstNode->commaPositions, ",");
        lua_setfield(L, -2, "expressions");
    }

    void serializeStat(Luau::AstStatExpr* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 1);

        serializeNodePreamble(node, "expression", "stat");

        node->expr->visit(this);
        lua_setfield(L, -2, "expression");
    }

    void serializeStat(Luau::AstStatLocal* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 4);

        serializeNodePreamble(node, "local", "stat");

        serializeToken(node->location.begin, "local");
        lua_setfield(L, -2, "localKeyword");

        const auto cstNode = lookupCstNode<Luau::CstStatLocal>(node);
        serializePunctuated(node->vars, cstNode->varsCommaPositions, ",", cstNode->varsAnnotationColonPositions);
        lua_setfield(L, -2, "variables");

        if (node->equalsSignLocation)
            serializeToken(node->equalsSignLocation->begin, "=");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "equals");

        serializePunctuated(node->values, cstNode->valuesCommaPositions, ",");
        lua_setfield(L, -2, "values");
    }

    void serializeStat(Luau::AstStatFor* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 11);

        const auto cstNode = lookupCstNode<Luau::CstStatFor>(node);

        serializeNodePreamble(node, "for", "stat");

        serializeToken(node->location.begin, "for");
        lua_setfield(L, -2, "forKeyword");

        serialize(node->var, /* createToken= */ true, std::make_optional(cstNode->annotationColonPosition));
        lua_setfield(L, -2, "variable");

        serializeToken(cstNode->equalsPosition, "=");
        lua_setfield(L, -2, "equals");

        node->from->visit(this);
        lua_setfield(L, -2, "from");

        serializeToken(cstNode->endCommaPosition, ",");
        lua_setfield(L, -2, "toComma");

        node->to->visit(this);
        lua_setfield(L, -2, "to");

        if (cstNode->stepCommaPosition.hasValue())
        {
            serializeToken(cstNode->stepCommaPosition, ",");
            lua_setfield(L, -2, "stepComma");
        }

        if (node->step)
            node->step->visit(this);
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "step");

        if (node->hasDo)
            serializeToken(node->doLocation.begin, "do");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "doKeyword");

        node->body->visit(this);
        lua_setfield(L, -2, "body");

        serializeToken(node->body->location.end, "end");
        lua_setfield(L, -2, "endKeyword");
    }

    void serializeStat(Luau::AstStatForIn* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 7);

        const auto cstNode = lookupCstNode<Luau::CstStatForIn>(node);

        serializeNodePreamble(node, "forin", "stat");

        serializeToken(node->location.begin, "for");
        lua_setfield(L, -2, "forKeyword");

        serializePunctuated(node->vars, cstNode->varsCommaPositions, ",", cstNode->varsAnnotationColonPositions);
        lua_setfield(L, -2, "variables");

        if (node->hasIn)
            serializeToken(node->inLocation.begin, "in");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "inKeyword");

        serializePunctuated(node->values, cstNode->valuesCommaPositions, ",");
        lua_setfield(L, -2, "values");

        if (node->hasDo)
            serializeToken(node->doLocation.begin, "do");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "doKeyword");

        node->body->visit(this);
        lua_setfield(L, -2, "body");

        serializeToken(node->body->location.end, "end");
        lua_setfield(L, -2, "endKeyword");
    }

    void serializeStat(Luau::AstStatAssign* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 3);

        const auto cstNode = lookupCstNode<Luau::CstStatAssign>(node);

        serializeNodePreamble(node, "assign", "stat");

        serializePunctuated(node->vars, cstNode->varsCommaPositions, ",");
        lua_setfield(L, -2, "variables");

        serializeToken(cstNode->equalsPosition, "=");
        lua_setfield(L, -2, "equals");

        serializePunctuated(node->values, cstNode->valuesCommaPositions, ",");
        lua_setfield(L, -2, "values");
    }

    void serializeStat(Luau::AstStatCompoundAssign* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 3);

        serializeNodePreamble(node, "compoundassign", "stat");

        node->var->visit(this);
        lua_setfield(L, -2, "variable");

        const auto cstNode = lookupCstNode<Luau::CstStatCompoundAssign>(node);
        serializeToken(cstNode->opPosition, (Luau::toString(node->op) + "=").data());
        lua_setfield(L, -2, "operand");

        node->value->visit(this);
        lua_setfield(L, -2, "value");
    }

    void serializeStat(Luau::AstStatFunction* node)
    {
        lua_rawcheckstack(L, 4);
        lua_createtable(L, 0, preambleSize + 2);

        serializeNodePreamble(node, "function", "stat");

        const auto cstNode = lookupCstNode<Luau::CstStatFunction>(node);

        // Serialization needs to happen in program-lexical order, so we serialize attributes and function keyword first
        serializeAttributes(node->func->attributes);

        serializeToken(cstNode->functionKeywordPosition, "function");

        node->name->visit(this);
        lua_setfield(L, -4, "name");

        serialize(node->func, AttributesAndFunctionKeywordSerialized);
        lua_setfield(L, -2, "func");
    }

    void serializeStat(Luau::AstStatLocalFunction* node)
    {
        lua_rawcheckstack(L, 4);
        lua_createtable(L, 0, preambleSize + 3);

        serializeNodePreamble(node, "localfunction", "stat");

        // Serialization needs to happen in program-lexical order, so we serialize attributes and function keyword before the func expr
        serializeAttributes(node->func->attributes);

        const auto cstNode = lookupCstNode<Luau::CstStatLocalFunction>(node);

        serializeToken(cstNode->localKeywordPosition, "local");
        lua_setfield(L, -3, "localKeyword");

        serializeToken(cstNode->functionKeywordPosition, "function");

        serialize(node->name);
        lua_setfield(L, -4, "name");

        serialize(node->func, AttributesAndFunctionKeywordSerialized);
        lua_setfield(L, -2, "func");
    }

    static Luau::AstArray<Luau::Position> splitArray(Luau::AstArray<Luau::Position> arr, size_t index)
    {
        if (arr.size < index)
            return arr;
        return {arr.data + index, arr.size - index};
    }

    void serializeStat(Luau::AstStatTypeAlias* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 9);

        serializeNodePreamble(node, "typealias", "stat");

        const auto cstNode = lookupCstNode<Luau::CstStatTypeAlias>(node);

        if (node->exported)
            serializeToken(node->location.begin, "export");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "export");

        serializeToken(cstNode->typeKeywordPosition, "type");
        lua_setfield(L, -2, "typeToken");

        serializeToken(node->nameLocation.begin, node->name.value);
        lua_setfield(L, -2, "name");

        if (node->generics.size > 0 || node->genericPacks.size > 0)
        {
            serializeToken(cstNode->genericsOpenPosition, "<");
            lua_setfield(L, -2, "openGenerics");

            auto commas = cstNode->genericsCommaPositions;
            serializePunctuated(node->generics, commas, ",");
            lua_setfield(L, -2, "generics");

            serializePunctuated(node->genericPacks, splitArray(commas, node->generics.size), ",");
            lua_setfield(L, -2, "genericPacks");

            serializeToken(cstNode->genericsClosePosition, ">");
            lua_setfield(L, -2, "closeGenerics");
        }

        serializeToken(cstNode->equalsPosition, "=");
        lua_setfield(L, -2, "equals");

        node->type->visit(this);
        lua_setfield(L, -2, "type");
    }

    void serializeStat(Luau::AstStatTypeFunction* node)
    {
        lua_rawcheckstack(L, 3);
        lua_createtable(L, 0, preambleSize + 4);

        const auto cstNode = lookupCstNode<Luau::CstStatTypeFunction>(node);

        serializeNodePreamble(node, "typefunction", "stat");

        if (node->exported)
            serializeToken(node->location.begin, "export");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "export");

        serializeToken(cstNode->typeKeywordPosition, "type");
        lua_setfield(L, -2, "type");

        serializeToken(cstNode->functionKeywordPosition, "function");

        serializeToken(node->nameLocation.begin, node->name.value);
        lua_setfield(L, -3, "name");

        serialize(node->body, FunctionKeywordSerialized);
        lua_setfield(L, -2, "body");
    }

    void serializeStat(Luau::AstStatError* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 3);

        serializeNodePreamble(node, "error", "stat");

        serializeExprs(node->expressions);
        lua_setfield(L, -2, "expressions");

        serializeStats(node->statements);
        lua_setfield(L, -2, "statements");

        // TODO: messageIndex reference
    }

    void serializeType(Luau::AstTypeReference* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 6);

        serializeNodePreamble(node, "reference", "type");

        const auto cstNode = node->prefix || node->hasParameterList ? lookupCstNode<Luau::CstTypeReference>(node) : nullptr;

        if (node->prefix)
        {
            LUAU_ASSERT(node->prefixLocation);
            serializeToken(node->prefixLocation->begin, node->prefix->value);
            lua_setfield(L, -2, "prefix");

            LUAU_ASSERT(cstNode);
            LUAU_ASSERT(cstNode->prefixPointPosition.hasValue());
            serializeToken(cstNode->prefixPointPosition, ".");
            lua_setfield(L, -2, "prefixPoint");
        }

        serializeToken(node->nameLocation.begin, node->name.value);
        lua_setfield(L, -2, "name");

        if (node->hasParameterList)
        {
            LUAU_ASSERT(cstNode);
            serializeToken(cstNode->openParametersPosition, "<");
            lua_setfield(L, -2, "openParameters");

            serializePunctuated(node->parameters, cstNode->parametersCommaPositions, ",");
            lua_setfield(L, -2, "parameters");

            serializeToken(cstNode->closeParametersPosition, ">");
            lua_setfield(L, -2, "closeParameters");
        }
    }

    void serializeType(Luau::AstTypeTable* node)
    {
        const auto cstNode = lookupCstNode<Luau::CstTypeTable>(node);

        if (cstNode->isArray)
        {
            lua_rawcheckstack(L, 2);
            lua_createtable(L, 0, preambleSize + 4);

            serializeNodePreamble(node, "array", "type");

            serializeToken(node->location.begin, "{");
            lua_setfield(L, -2, "openBrace");

            if (node->indexer->accessLocation)
            {
                LUAU_ASSERT(node->indexer->access != Luau::AstTableAccess::ReadWrite);
                serializeToken(node->indexer->accessLocation->begin, node->indexer->access == Luau::AstTableAccess::Read ? "read" : "write");
            }
            else
                lua_pushnil(L);
            lua_setfield(L, -2, "access");

            node->indexer->resultType->visit(this);
            lua_setfield(L, -2, "type");

            serializeToken(Luau::Position{node->location.end.line, node->location.end.column - 1}, "}");
            lua_setfield(L, -2, "closeBrace");

            return;
        }

        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 3);

        serializeNodePreamble(node, "table", "type");

        serializeToken(node->location.begin, "{");
        lua_setfield(L, -2, "openBrace");

        lua_createtable(L, cstNode->items.size, 0);
        const Luau::AstTableProp* prop = node->props.begin();
        for (size_t i = 0; i < cstNode->items.size; i++)
        {
            lua_rawcheckstack(L, 2);
            lua_createtable(L, 0, 8);

            Luau::CstTypeTable::Item item = cstNode->items.data[i];

            if (item.kind == Luau::CstTypeTable::Item::Kind::Indexer)
            {
                LUAU_ASSERT(node->indexer);

                lua_pushstring(L, "indexer");
                lua_setfield(L, -2, "kind");

                if (node->indexer->accessLocation)
                {
                    LUAU_ASSERT(node->indexer->access != Luau::AstTableAccess::ReadWrite);
                    serializeToken(node->indexer->accessLocation->begin, node->indexer->access == Luau::AstTableAccess::Read ? "read" : "write");
                }
                else
                    lua_pushnil(L);
                lua_setfield(L, -2, "access");

                serializeToken(item.indexerOpenPosition, "[");
                lua_setfield(L, -2, "indexerOpen");

                node->indexer->indexType->visit(this);
                lua_setfield(L, -2, "key");

                serializeToken(item.indexerClosePosition, "]");
                lua_setfield(L, -2, "indexerClose");

                serializeToken(item.colonPosition, ":");
                lua_setfield(L, -2, "colon");

                node->indexer->resultType->visit(this);
                lua_setfield(L, -2, "value");

                if (item.separator != Luau::CstExprTable::Separator::Missing)
                    serializeToken(item.separatorPosition, item.separator == Luau::CstExprTable::Separator::Comma ? "," : ";");
                else
                    lua_pushnil(L);
                lua_setfield(L, -2, "separator");
            }
            else
            {
                if (item.kind == Luau::CstTypeTable::Item::Kind::StringProperty)
                {
                    lua_pushstring(L, "stringproperty");
                    lua_setfield(L, -2, "kind");
                }
                else
                {
                    lua_pushstring(L, "property");
                    lua_setfield(L, -2, "kind");
                }

                if (prop->accessLocation)
                {
                    LUAU_ASSERT(prop->access != Luau::AstTableAccess::ReadWrite);
                    serializeToken(prop->accessLocation->begin, prop->access == Luau::AstTableAccess::Read ? "read" : "write");
                }
                else
                    lua_pushnil(L);
                lua_setfield(L, -2, "access");

                if (item.kind == Luau::CstTypeTable::Item::Kind::StringProperty)
                {
                    serializeToken(item.indexerOpenPosition, "[");
                    lua_setfield(L, -2, "indexerOpen");

                    {
                        lua_rawcheckstack(L, 2);
                        lua_createtable(L, 0, preambleSize + 2);

                        Luau::Position initialPosition = item.stringPosition;
                        Luau::Position endPosition = {
                            initialPosition.line, initialPosition.column + static_cast<uint32_t>(strlen(item.stringInfo->sourceString.data))
                        };
                        withLocation(Luau::Location{initialPosition, endPosition});

                        lua_pushstring(L, "type");
                        lua_setfield(L, -2, "kind");

                        lua_pushstring(L, "string");
                        lua_setfield(L, -2, "tag");

                        switch (item.stringInfo->quoteStyle)
                        {
                        case Luau::CstExprConstantString::QuoteStyle::QuotedSingle:
                            lua_pushstring(L, "single");
                            break;
                        case Luau::CstExprConstantString::QuoteStyle::QuotedDouble:
                            lua_pushstring(L, "double");
                            break;
                        default:
                            refuse(item.stringPosition);
                        }
                        lua_setfield(L, -2, "quoteStyle");

                        serializeUncheckedToken(item.stringPosition, item.stringInfo->sourceString.data);
                        lua_setfield(L, -2, "token");

                        // Unlike normal tokens, string content contains quotation marks that were not included during advancement
                        // For simplicity, lets set the current position manually
                        // If string part was single line, end position = current position + 2 (start and end character)
                        // If string parts was multi line, end position = current position + 1 (just end character)
                        if (initialPosition.line == currentPosition.line)
                            currentPosition.column += 2;
                        else
                            currentPosition.column += 1;
                    }
                    lua_setfield(L, -2, "key");

                    serializeToken(item.indexerClosePosition, "]");
                    lua_setfield(L, -2, "indexerClose");
                }
                else
                {
                    serializeToken(prop->location.begin, prop->name.value);
                    lua_setfield(L, -2, "key");
                }

                serializeToken(item.colonPosition, ":");
                lua_setfield(L, -2, "colon");

                prop->type->visit(this);
                lua_setfield(L, -2, "value");

                if (item.separator != Luau::CstExprTable::Separator::Missing)
                    serializeToken(item.separatorPosition, item.separator == Luau::CstExprTable::Separator::Comma ? "," : ";");
                else
                    lua_pushnil(L);
                lua_setfield(L, -2, "separator");

                ++prop;
            }
            lua_rawseti(L, -2, i + 1);
        }
        lua_setfield(L, -2, "entries");

        serializeToken(Luau::Position{node->location.end.line, node->location.end.column - 1}, "}");
        lua_setfield(L, -2, "closeBrace");
    }

    void serializeType(Luau::AstTypeFunction* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 10);

        serializeNodePreamble(node, "function", "type");

        const auto cstNode = lookupCstNode<Luau::CstTypeFunction>(node);

        if (node->generics.size > 0 || node->genericPacks.size > 0)
        {
            serializeToken(cstNode->openGenericsPosition, "<");
            lua_setfield(L, -2, "openGenerics");

            auto commas = cstNode->genericsCommaPositions;
            serializePunctuated(node->generics, commas, ",");
            lua_setfield(L, -2, "generics");

            serializePunctuated(node->genericPacks, splitArray(commas, node->generics.size), ",");
            lua_setfield(L, -2, "genericPacks");

            serializeToken(cstNode->closeGenericsPosition, ">");
            lua_setfield(L, -2, "closeGenerics");
        }

        serializeToken(cstNode->openArgsPosition, "(");
        lua_setfield(L, -2, "openParens");

        lua_createtable(L, node->argTypes.types.size, 0);
        for (size_t i = 0; i < node->argTypes.types.size; i++)
        {
            lua_rawcheckstack(L, 2);
            lua_createtable(L, 0, 2);

            {
                lua_rawcheckstack(L, 2);
                lua_createtable(L, 0, 3);
                if (i < node->argNames.size && node->argNames.data[i].has_value())
                    serializeToken(node->argNames.data[i]->second.begin, node->argNames.data[i]->first.value);
                else
                    lua_pushnil(L);
                lua_setfield(L, -2, "name");

                if (i < cstNode->argumentNameColonPositions.size && cstNode->argumentNameColonPositions.data[i].hasValue())
                    serializeToken(cstNode->argumentNameColonPositions.data[i], ":");
                else
                    lua_pushnil(L);
                lua_setfield(L, -2, "colon");

                node->argTypes.types.data[i]->visit(this);
                lua_setfield(L, -2, "type");
            }
            lua_setfield(L, -2, "node");

            if (i < cstNode->argumentsCommaPositions.size)
                serializeToken(cstNode->argumentsCommaPositions.data[i], ",");
            else
                lua_pushnil(L);
            lua_setfield(L, -2, "separator");

            lua_rawseti(L, -2, i + 1);
        }
        lua_setfield(L, -2, "parameters");

        if (node->argTypes.tailType)
            node->argTypes.tailType->visit(this);
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "vararg");

        serializeToken(cstNode->closeArgsPosition, ")");
        lua_setfield(L, -2, "closeParens");

        serializeToken(cstNode->returnArrowPosition, "->");
        lua_setfield(L, -2, "returnArrow");

        serializeReturnTypes(node->returnTypes);
        lua_setfield(L, -2, "returnTypes");
    }

    void serializeType(Luau::AstTypeTypeof* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 4);

        serializeNodePreamble(node, "typeof", "type");

        serializeToken(node->location.begin, "typeof");
        lua_setfield(L, -2, "typeof");

        const auto cstNode = lookupCstNode<Luau::CstTypeTypeof>(node);
        serializeToken(cstNode->openPosition, "(");
        lua_setfield(L, -2, "openParens");

        node->expr->visit(this);
        lua_setfield(L, -2, "expression");

        serializeToken(cstNode->closePosition, ")");
        lua_setfield(L, -2, "closeParens");
    }

    void serializeType(Luau::AstTypeUnion* node)
    {
        const auto cstNode = lookupCstNode<Luau::CstTypeUnion>(node);

        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 2);

        serializeNodePreamble(node, "union", "type");

        if (cstNode->leadingPosition.hasValue())
            serializeToken(cstNode->leadingPosition, "|");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "leading");

        lua_createtable(L, node->types.size, 0);
        size_t separatorPositions = 0;
        for (size_t i = 0; i < node->types.size; i++)
        {
            lua_rawcheckstack(L, 2);
            lua_createtable(L, 0, 2);

            if (node->types.data[i]->is<Luau::AstTypeOptional>())
            {
                lua_createtable(L, 0, preambleSize + 1);

                serializeNodePreamble(node->types.data[i], "optional", "type");

                serializeToken(node->types.data[i]->location.begin, "?");
                lua_setfield(L, -2, "token");

                lua_setfield(L, -2, "node");

                // Since this option is an optional type, the separator is always present unless it's the last type
                if (i < node->types.size - 1 && separatorPositions < cstNode->separatorPositions.size)
                {
                    serializeToken(cstNode->separatorPositions.data[separatorPositions], "|");
                    separatorPositions++;
                }
                else
                    lua_pushnil(L);
                lua_setfield(L, -2, "separator");
            }
            else
            {
                node->types.data[i]->visit(this);
                lua_setfield(L, -2, "node");

                // If the next type is optional, we don't have a separator token
                if (i < node->types.size - 1 && !node->types.data[i + 1]->is<Luau::AstTypeOptional>() &&
                    separatorPositions < cstNode->separatorPositions.size)
                {
                    serializeToken(cstNode->separatorPositions.data[separatorPositions], "|");
                    separatorPositions++;
                }
                else
                    lua_pushnil(L);
                lua_setfield(L, -2, "separator");
            }

            lua_rawseti(L, -2, i + 1);
        }
        lua_setfield(L, -2, "types");
    }

    void serializeType(Luau::AstTypeIntersection* node)
    {
        const auto cstNode = lookupCstNode<Luau::CstTypeIntersection>(node);

        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 2);

        serializeNodePreamble(node, "intersection", "type");

        if (cstNode->leadingPosition.hasValue())
            serializeToken(cstNode->leadingPosition, "&");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "leading");

        serializePunctuated(node->types, cstNode->separatorPositions, "&");
        lua_setfield(L, -2, "types");
    }

    void serializeType(Luau::AstTypeSingletonBool* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 2);

        serializeNodePreamble(node, "boolean", "type");

        lua_pushboolean(L, node->value);
        lua_setfield(L, -2, "value");

        serializeToken(node->location.begin, node->value ? "true" : "false");
        lua_setfield(L, -2, "token");
    }

    void serializeType(Luau::AstTypeSingletonString* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 2);

        const auto cstNode = lookupCstNode<Luau::CstTypeSingletonString>(node);
        serializeNodePreamble(node, "string", "type");

        switch (cstNode->quoteStyle)
        {
        case Luau::CstExprConstantString::QuoteStyle::QuotedSingle:
            lua_pushstring(L, "single");
            break;
        case Luau::CstExprConstantString::QuoteStyle::QuotedDouble:
            lua_pushstring(L, "double");
            break;
        default:
            refuse(node->location.begin);
        }
        lua_setfield(L, -2, "quoteStyle");

        serializeUncheckedToken(node->location.begin, cstNode->sourceString.data);
        lua_setfield(L, -2, "token");

        // Unlike normal tokens, string content contains quotation marks that were not included during advancement
        // For simplicity, lets set the current position manually
        LUAU_ASSERT(currentPosition <= node->location.end);
        currentPosition = node->location.end;
    }

    void serializeType(Luau::AstTypeGroup* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 3);

        serializeNodePreamble(node, "group", "type");

        serializeToken(node->location.begin, "(");
        lua_setfield(L, -2, "openParens");

        node->type->visit(this);
        lua_setfield(L, -2, "type");

        serializeToken(Luau::Position{node->location.end.line, node->location.end.column - 1}, ")");
        lua_setfield(L, -2, "closeParens");
    }

    void serializeType(Luau::AstGenericType* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 3);

        serializeNodePreamble(node, "generic", "type");

        const auto cstNode = lookupCstNode<Luau::CstGenericType>(node);

        serializeToken(node->location.begin, node->name.value);
        lua_setfield(L, -2, "name");

        if (node->defaultValue)
            serializeToken(cstNode->defaultEqualsPosition, "=");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "equals");

        if (node->defaultValue)
            node->defaultValue->visit(this);
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "default");
    }

    void serializeType(Luau::AstGenericTypePack* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 4);

        serializeNodePreamble(node, "generic", "typepack");

        const auto cstNode = lookupCstNode<Luau::CstGenericTypePack>(node);

        serializeToken(node->location.begin, node->name.value);
        lua_setfield(L, -2, "name");

        serializeToken(cstNode->ellipsisPosition, "...");
        lua_setfield(L, -2, "ellipsis");

        if (node->defaultValue)
            serializeToken(cstNode->defaultEqualsPosition, "=");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "equals");

        if (node->defaultValue)
            node->defaultValue->visit(this);
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "default");
    }

    // With Luau 0.716, the parentheses of `-> (number, ...string)` were not in the tree. Lute 1.0.0 has them in the
    // whitespace of the tokens next to them, and its tests want that. They are in the tree everywhere else.
    void serializeReturnTypes(Luau::AstTypePack* node)
    {
        const auto pack = node->as<Luau::AstTypePackExplicit>();
        if (!pack || pack->typeList.types.size != 1 || !pack->typeList.tailType)
            return node->visit(this);

        const auto cstNode = lookupCstNode<Luau::CstTypePackExplicit>(pack);
        offsetsAllowedInTrivia.insert(offsetOf(cstNode->openParenthesesPosition));
        offsetsAllowedInTrivia.insert(offsetOf(cstNode->closeParenthesesPosition));
        serializeTypePack(pack, /* hasParentheses= */ false);
    }

    void serializeTypePack(Luau::AstTypePackExplicit* node, bool hasParentheses = true)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 4);

        serializeNodePreamble(node, "explicit", "typepack");

        const auto cstNode = lookupCstNode<Luau::CstTypePackExplicit>(node);

        if (hasParentheses && cstNode->openParenthesesPosition.hasValue())
            serializeToken(cstNode->openParenthesesPosition, "(");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "openParens");

        serializePunctuated(node->typeList.types, cstNode->commaPositions, ",");
        lua_setfield(L, -2, "types");

        if (node->typeList.tailType)
            node->typeList.tailType->visit(this);
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "tailType");

        if (hasParentheses && cstNode->closeParenthesesPosition.hasValue())
            serializeToken(cstNode->closeParenthesesPosition, ")");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "closeParens");
    }

    void serializeTypePack(Luau::AstTypePackGeneric* node)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 2);

        serializeNodePreamble(node, "generic", "typepack");

        serializeToken(node->location.begin, node->genericName.value);
        lua_setfield(L, -2, "name");

        const auto cstNode = lookupCstNode<Luau::CstTypePackGeneric>(node);
        serializeToken(cstNode->ellipsisPosition, "...");
        lua_setfield(L, -2, "ellipsis");
    }

    void serializeTypePack(Luau::AstTypePackVariadic* node, bool forVarArg = false)
    {
        lua_rawcheckstack(L, 2);
        lua_createtable(L, 0, preambleSize + 2);

        serializeNodePreamble(node, "variadic", "typepack");

        if (!forVarArg)
            serializeToken(node->location.begin, "...");
        else
            lua_pushnil(L);
        lua_setfield(L, -2, "ellipsis");

        node->variadicType->visit(this);
        lua_setfield(L, -2, "type");
    }

    // Only for what has no function of its own below.
    bool visit(Luau::AstNode* node) override
    {
        refuse(node->location.begin);
    }

    bool visit(Luau::AstExprGroup* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprConstantNil* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprConstantBool* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprConstantNumber* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprConstantString* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprLocal* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprGlobal* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprVarargs* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprCall* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprInstantiate* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprIndexName* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprIndexExpr* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprFunction* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprTable* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprUnary* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprBinary* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprTypeAssertion* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprIfElse* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprInterpString* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstExprError* node) override
    {
        serialize(node);
        return false;
    }

    bool visit(Luau::AstStatBlock* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatIf* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatWhile* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatRepeat* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatBreak* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatContinue* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatReturn* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatExpr* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatLocal* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatFor* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatForIn* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatAssign* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatCompoundAssign* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatFunction* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatLocalFunction* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatTypeAlias* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatTypeFunction* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstStatError* node) override
    {
        serializeStat(node);
        return false;
    }

    bool visit(Luau::AstTypeReference* node) override
    {
        serializeType(node);
        return false;
    }

    bool visit(Luau::AstTypeTable* node) override
    {
        serializeType(node);
        return false;
    }

    bool visit(Luau::AstTypeFunction* node) override
    {
        serializeType(node);
        return false;
    }

    bool visit(Luau::AstTypeTypeof* node) override
    {
        serializeType(node);
        return false;
    }

    bool visit(Luau::AstTypeUnion* node) override
    {
        serializeType(node);
        return false;
    }

    bool visit(Luau::AstTypeIntersection* node) override
    {
        serializeType(node);
        return false;
    }

    bool visit(Luau::AstTypeSingletonBool* node) override
    {
        serializeType(node);
        return false;
    }

    bool visit(Luau::AstTypeSingletonString* node) override
    {
        serializeType(node);
        return false;
    }

    bool visit(Luau::AstTypePackExplicit* node) override
    {
        serializeTypePack(node);
        return false;
    }

    bool visit(Luau::AstTypePackVariadic* node) override
    {
        serializeTypePack(node);
        return false;
    }

    bool visit(Luau::AstTypePackGeneric* node) override
    {
        serializeTypePack(node);
        return false;
    }

    bool visit(Luau::AstTypeGroup* node) override
    {
        serializeType(node);
        return false;
    }

    bool visit(Luau::AstGenericType* node) override
    {
        serializeType(node);
        return false;
    }

    bool visit(Luau::AstGenericTypePack* node) override
    {
        serializeType(node);
        return false;
    }
};

// As in Luau's type checker, which is not part of neoc.
static std::string toString(const Luau::Position& position)
{
    return "(" + std::to_string(position.line) + ", " + std::to_string(position.column) + ")";
}

static void raiseErrors(lua_State* L, const std::vector<Luau::ParseError>& errors)
{
    if (errors.empty())
        return;

    std::string message;
    for (const Luau::ParseError& error : errors)
    {
        const Luau::Location& location = error.getLocation();
        message += toString(location.begin) + " - " + toString(location.end) + ": " + error.getMessage() + "\n";
    }
    luaL_error(L, "parsing failed:\n%s", message.c_str());
}

int luau_parse(lua_State* L)
{
    std::string source = checkSource(L, 1);

    SourceResult result = parse(source);

    raiseErrors(L, result.parseResult.errors);
    checkDepth(L, result.parseResult.root);

    lua_rawcheckstack(L, 6);

    // Before the result, because it has a table of its own on the stack.
    AstSerialize serializer{L, source, std::move(result.parseResult.cstNodeMap), std::move(result.parseResult.commentLocations)};

    lua_createtable(L, 0, 4);

    result.parseResult.root->visit(&serializer);
    lua_setfield(L, -2, "root");

    serializer.serializeEof(result.parseResult.root->location.end);
    lua_setfield(L, -2, "eof");

    lua_pushnumber(L, result.parseResult.lines);
    lua_setfield(L, -2, "lines");

    lua_createtable(L, serializer.lineOffsets.size(), 0);
    for (size_t i = 0; i < serializer.lineOffsets.size(); i++)
    {
        lua_pushinteger(L, i + 1);
        lua_pushnumber(L, serializer.lineOffsets[i] + 1);
        lua_settable(L, -3);
    }
    lua_setfield(L, -2, "lineOffsets");

    deepFreeze(L);

    return 1;
}

int luau_parseexpr(lua_State* L)
{
    std::string source = checkSource(L, 1);

    ExprResult result = parseExpr(source);

    raiseErrors(L, result.parseResult.errors);
    checkDepth(L, result.parseResult.root);

    AstSerialize serializer{L, source, std::move(result.parseResult.cstNodeMap), std::move(result.parseResult.commentLocations)};
    result.parseResult.root->visit(&serializer);

    deepFreeze(L);

    return 1;
}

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

inline int check_int_field(lua_State* L, int obj_idx, const char* field_name, int default_value)
{
    bool is_nil = lua_getfield(L, obj_idx, field_name) == LUA_TNIL;

    int is_num;
    int value = lua_tointegerx(L, -1, &is_num);
    lua_pop(L, 1);

    if (is_nil)
        return default_value;
    if (!is_num)
        luaL_errorL(L, "Expected number for field \"%s\"", field_name);

    return value;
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

int compile_luau(lua_State* L)
{
    Luau::CompileOptions opts{};

    if (lua_type(L, 2) == LUA_TTABLE)
    {
        opts.optimizationLevel = check_int_field(L, 2, "optimizationlevel", 1);
        opts.debugLevel = check_int_field(L, 2, "debuglevel", 1);
        opts.coverageLevel = check_int_field(L, 2, "coveragelevel", 1);
    }

    // Only copied now, because a metamethod of the options can call this again.
    std::string source = checkSource(L, 1);
    std::string bytecode = compile(L, source, opts);

    memcpy(lua_newuserdata(L, bytecode.size()), bytecode.data(), bytecode.size());

    pushCompileResultMetatable(L);
    lua_setmetatable(L, -2);

    return 1;
}

int load_luau(lua_State* L)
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

} // namespace

// The functions behind these keep the names that they have in Lute, so that the two files can be compared.
extern "C"
{

int lute_parse(lua_State* L)
{
    return luau_parse(L);
}

int lute_parse_expression(lua_State* L)
{
    return luau_parseexpr(L);
}

int lute_create_span(lua_State* L)
{
    return createSpan(L);
}

int lute_compile(lua_State* L)
{
    return compile_luau(L);
}

int lute_load(lua_State* L)
{
    return load_luau(L);
}
}
