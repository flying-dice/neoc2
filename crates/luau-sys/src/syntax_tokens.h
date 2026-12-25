// The tokens of a source with what is between them, for `syntax.cpp`. From the same file of Lute, see there.

#pragma once

#include "Luau/Ast.h"
#include "Luau/Common.h"
#include "Luau/Cst.h"
#include "Luau/Location.h"
#include "Luau/ParseResult.h"

#include "lua.h"
#include "lualib.h"

#include <algorithm>
#include <cstring>
#include <string_view>
#include <utility>
#include <vector>

namespace
{

constexpr const char kSpace[] = " \t\r\n\v\f;";
constexpr const char kSpanType[] = "span";

static std::vector<size_t> computeLineOffsets(std::string_view content)
{
    std::vector<size_t> result{};
    result.emplace_back(0);

    for (size_t i = 0; i < content.size(); i++)
    {
        auto ch = content[i];
        if (ch == '\r' || ch == '\n')
        {
            if (ch == '\r' && i + 1 < content.size() && content[i + 1] == '\n')
            {
                i++;
            }
            result.push_back(i + 1);
        }
    }
    return result;
}

struct Trivia
{
    enum TriviaKind
    {
        Whitespace,
        SingleLineComment,
        MultiLineComment,
    };

    TriviaKind kind;
    Luau::Location location;
    std::string_view text;
};

struct Span
{
    uint32_t beginLine;
    uint32_t beginColumn;
    uint32_t endLine;
    uint32_t endColumn;
};

static Span checkSpan(lua_State* L, int index)
{
    lua_checkstack(L, 1);

    if (!lua_istable(L, index))
        luaL_typeerror(L, index, "span");

    if (lua_getfield(L, index, "beginLine") == LUA_TNIL)
        luaL_typeerror(L, index, "span");
    int beginLine = lua_tonumber(L, -1);
    lua_pop(L, 1);

    if (lua_getfield(L, index, "beginColumn") == LUA_TNIL)
        luaL_typeerror(L, index, "span");
    int beginColumn = lua_tonumber(L, -1);
    lua_pop(L, 1);

    if (lua_getfield(L, index, "endLine") == LUA_TNIL)
        luaL_typeerror(L, index, "span");
    int endLine = lua_tonumber(L, -1);
    lua_pop(L, 1);

    if (lua_getfield(L, index, "endColumn") == LUA_TNIL)
        luaL_typeerror(L, index, "span");
    int endColumn = lua_tonumber(L, -1);
    lua_pop(L, 1);

    return {static_cast<uint32_t>(beginLine), static_cast<uint32_t>(beginColumn), static_cast<uint32_t>(endLine), static_cast<uint32_t>(endColumn)};
}

static int ltSpan(lua_State* L)
{
    Span lhs = checkSpan(L, 1);
    Span rhs = checkSpan(L, 2);

    lua_checkstack(L, 2);

    // Compare beginnings, and if they're equal, compare ends
    if (lhs.beginLine < rhs.beginLine || (lhs.beginLine == rhs.beginLine && lhs.beginColumn < rhs.beginColumn))
        lua_pushboolean(L, 1);
    else if (lhs.beginLine == rhs.beginLine && lhs.beginColumn == rhs.beginColumn)
    {
        if (lhs.endLine < rhs.endLine || (lhs.endLine == rhs.endLine && lhs.endColumn < rhs.endColumn))
            lua_pushboolean(L, 1);
        else
            lua_pushboolean(L, 0);
    }
    else
        lua_pushboolean(L, 0);

    return 1;
}

static void pushSpanMetatable(lua_State* L)
{
    lua_rawcheckstack(L, 2);

    if (luaL_newmetatable(L, kSpanType))
    {
        lua_pushcfunction(L, ltSpan, "span.__lt");
        lua_setfield(L, -2, "__lt");

        lua_setreadonly(L, -1, 1);
    }
}

// Writes tokens with the whitespace and comments around them, for the tree that `syntax.cpp` makes of them.
struct TokenSerialize : Luau::AstVisitor
{
    lua_State* L;
    Luau::CstNodeMap cstNodeMap;
    std::string_view source;
    Luau::Position currentPosition{0, 0};
    std::vector<size_t> lineOffsets;
    std::vector<Luau::Comment> commentLocations;
    // Where there is something else than space and comments between two tokens.
    std::vector<size_t> leftOut;

    // absolute index for the table where we're storing locals
    int localTableIndex;
    // reference to previously serialized token
    int lastTokenRef = LUA_NOREF;

    TokenSerialize(lua_State* L, std::string_view source, Luau::CstNodeMap cstNodeMap, std::vector<Luau::Comment> commentLocations)
        : L(L)
        , cstNodeMap(std::move(cstNodeMap))
        , source(source)
        , lineOffsets(computeLineOffsets(source))
        , commentLocations(std::move(commentLocations))
    {
        lua_createtable(L, 0, 0);
        localTableIndex = lua_absindex(L, -1);
    }

    ~TokenSerialize()
    {
        // Otherwise the VM keeps the last token of each source, and what that leads to.
        if (lastTokenRef != LUA_NOREF)
            lua_unref(L, lastTokenRef);
    }

    TokenSerialize(const TokenSerialize&) = delete;
    TokenSerialize& operator=(const TokenSerialize&) = delete;

    template<typename T>
    T* lookupCstNode(Luau::AstNode* astNode)
    {
        const auto cstNode = cstNodeMap.find(astNode);
        T* result = cstNode ? (*cstNode)->as<T>() : nullptr;
        if (!result)
            refuse(astNode->location.begin);
        return result;
    }

    // Lute 1.0.0 leaves out what it does not know, or crashes. Every token goes through `serializeToken`, so what is
    // left out would be in the whitespace between two tokens, or not where a token should be.
    [[noreturn]] void refuse(Luau::Position position)
    {
        luaL_error(L, "Lute has no shape for the syntax at %d:%d", int(position.line + 1), int(position.column + 1));
    }

    size_t offsetOf(Luau::Position position)
    {
        if (position.line >= lineOffsets.size() || lineOffsets[position.line] + position.column > source.size())
            refuse(currentPosition);
        return lineOffsets[position.line] + position.column;
    }

    void advancePosition(std::string_view contents)
    {
        if (contents.empty())
            return;

        size_t index = 0;
        size_t numLines = 0;
        while (true)
        {
            auto newlinePos = contents.find('\n', index);
            if (newlinePos == std::string::npos)
                break;
            numLines++;
            index = newlinePos + 1;
        }

        currentPosition.line += numLines;
        if (numLines > 0)
            currentPosition.column = unsigned(contents.size()) - index;
        else
            currentPosition.column += unsigned(contents.size());
    }

    std::vector<Trivia> extractWhitespace(const Luau::Position& newPos)
    {
        auto beginPosition = currentPosition;

        LUAU_ASSERT(currentPosition < newPos);
        size_t startOffset = offsetOf(currentPosition);
        size_t endOffset = offsetOf(newPos);

        std::string_view trivia = source.substr(startOffset, endOffset - startOffset);
        // Lute has semicolons between statements in the whitespace too.
        for (size_t i = trivia.find_first_not_of(kSpace); i != std::string_view::npos; i = trivia.find_first_not_of(kSpace, i + 1))
            if (std::find(leftOut.begin(), leftOut.end(), startOffset + i) == leftOut.end())
                refuse(currentPosition);

        // Tokenize whitespace into smaller parts. Whitespace is separated by `\n` characters
        std::vector<Trivia> result;

        while (!trivia.empty())
        {
            auto index = trivia.find('\n');
            std::string_view part;
            if (index == std::string::npos)
                part = trivia;
            else
            {
                part = trivia.substr(0, index + 1);
                trivia.remove_prefix(index + 1);
            }

            advancePosition(part);
            result.push_back(Trivia{Trivia::Whitespace, Luau::Location{beginPosition, currentPosition}, part});
            beginPosition = currentPosition;

            if (index == std::string::npos)
                break;
        }
        LUAU_ASSERT(currentPosition == newPos);

        return result;
    }

    std::vector<Trivia> extractTrivia(const Luau::Position& newPos)
    {
        if (newPos < currentPosition)
            refuse(newPos);
        if (currentPosition == newPos)
            return {};

        std::vector<Trivia> result;

        const auto isBefore = [](const Luau::Comment& comment, const Luau::Position& position)
        {
            return comment.location.begin < position;
        };
        auto comment = std::lower_bound(commentLocations.begin(), commentLocations.end(), currentPosition, isBefore);
        for (; comment != commentLocations.end() && comment->location.end <= newPos; ++comment)
        {
            if (currentPosition < comment->location.begin)
            {
                auto whitespace = extractWhitespace(comment->location.begin);
                result.insert(result.end(), whitespace.begin(), whitespace.end());
            }

            size_t startOffset = offsetOf(comment->location.begin);
            size_t endOffset = offsetOf(comment->location.end);

            std::string_view commentText = source.substr(startOffset, endOffset - startOffset);

            // TODO: advancePosition is more of a debug check - we can probably just set currentPosition directly here
            advancePosition(commentText);
            LUAU_ASSERT(currentPosition == comment->location.end);

            // TODO: currently the text includes the `--` / `--[[` characters, should it?
            LUAU_ASSERT(comment->type != Luau::Lexeme::BrokenComment);
            auto kind = comment->type == Luau::Lexeme::Comment ? Trivia::SingleLineComment : Trivia::MultiLineComment;
            result.emplace_back(Trivia{kind, comment->location, commentText});
        }

        if (currentPosition < newPos)
        {
            auto whitespace = extractWhitespace(newPos);
            result.insert(result.end(), whitespace.begin(), whitespace.end());
        }

        LUAU_ASSERT(currentPosition == newPos);

        return result;
    }

    // Splits a list of trivia into trailing trivia for the previous token, and leading trivia for the next token
    // The trailing trivia consists of all trivia up to and including the first '\n' character seen
    static std::pair<std::vector<Trivia>, std::vector<Trivia>> splitTrivia(std::vector<Trivia> trivia)
    {
        size_t i = 0;
        for (i = 0; i < trivia.size(); i++)
        {
            if (trivia[i].kind == Trivia::Whitespace && trivia[i].text.find('\n') != std::string::npos)
                break;
        }

        if (i == trivia.size())
            return {trivia, {}};

        auto middleIter(trivia.begin());
        std::advance(middleIter, i + 1);

        return {std::vector<Trivia>(trivia.begin(), middleIter), std::vector<Trivia>(middleIter, trivia.end())};
    }

    void serialize(Luau::Location location)
    {
        lua_rawcheckstack(L, 2);

        lua_createtable(L, 0, 4);

        lua_pushinteger(L, location.begin.line + 1);
        lua_setfield(L, -2, "beginLine");

        lua_pushinteger(L, location.begin.column + 1);
        lua_setfield(L, -2, "beginColumn");

        lua_pushinteger(L, location.end.line + 1);
        lua_setfield(L, -2, "endLine");

        lua_pushinteger(L, location.end.column + 1);
        lua_setfield(L, -2, "endColumn");

        pushSpanMetatable(L);
        lua_setmetatable(L, -2);

        lua_setreadonly(L, -1, 1);
    }

    void withLocation(Luau::Location location)
    {
        serialize(location);
        lua_setfield(L, -2, "location");
    }

    // preambleSize should encode the size of the fields we're setting up for _all_ nodes. It consists of tag, kind, and location.
    static const size_t preambleSize = 3;
    void serializeNodePreamble(Luau::AstNode* node, const char* tag, const char* kind)
    {
        lua_rawcheckstack(L, 2);

        lua_pushstring(L, tag);
        lua_setfield(L, -2, "tag");

        lua_pushstring(L, kind);
        lua_setfield(L, -2, "kind");

        withLocation(node->location);
    }

    void serializeTrivia(const std::vector<Trivia>& trivia)
    {
        lua_rawcheckstack(L, 3);
        lua_createtable(L, trivia.size(), 0);

        for (size_t i = 0; i < trivia.size(); i++)
        {
            lua_createtable(L, 0, 3);

            switch (trivia[i].kind)
            {
            case Trivia::Whitespace:
                lua_pushstring(L, "whitespace");
                break;
            case Trivia::SingleLineComment:
                lua_pushstring(L, "comment");
                break;
            case Trivia::MultiLineComment:
                lua_pushstring(L, "blockcomment");
                break;
            }
            lua_setfield(L, -2, "tag");

            serialize(trivia[i].location);
            lua_setfield(L, -2, "location");

            lua_pushlstring(L, trivia[i].text.data(), trivia[i].text.size());
            lua_setfield(L, -2, "text");

            lua_rawseti(L, -2, i + 1);
        }
    }

    // For correct trivia computation, everything must end up going through serializeToken
    void serializeToken(Luau::Position position, const char* text)
    {
        if (source.substr(offsetOf(position), strlen(text)) != text)
            refuse(position);
        serializeQuoted(position, text);
    }

    // For what is inside of quotes, where the position is the one of the quote.
    void serializeQuoted(Luau::Position position, const char* text)
    {
        lua_rawcheckstack(L, 3);
        lua_createtable(L, 0, 5);

        const auto trivia = extractTrivia(position);
        if (lastTokenRef != LUA_NOREF)
        {
            const auto [trailingTrivia, leadingTrivia] = splitTrivia(trivia);

            lua_getref(L, lastTokenRef);
            LUAU_ASSERT(lua_istable(L, -1));

            serializeTrivia(trailingTrivia);
            lua_setfield(L, -2, "trailingTrivia");
            lua_pop(L, 1);
            lua_unref(L, lastTokenRef);
            lastTokenRef = LUA_NOREF;

            serializeTrivia(leadingTrivia);
        }
        else
        {
            serializeTrivia(trivia);
        }
        LUAU_ASSERT(lua_istable(L, -2));
        lua_setfield(L, -2, "leadingTrivia");

        size_t textLength = strlen(text);

        Luau::Position endPosition{position.line, position.column + static_cast<uint32_t>(textLength)};
        serialize(Luau::Location{position, endPosition});
        lua_setfield(L, -2, "location");

        lua_pushlstring(L, text, textLength);
        lua_setfield(L, -2, "text");
        advancePosition(text);

        lua_createtable(L, 0, 0);
        lua_setfield(L, -2, "trailingTrivia");

        lua_pushstring(L, "token");
        lua_setfield(L, -2, "kind");

        lastTokenRef = lua_ref(L, -1);
    }
};

} // namespace
