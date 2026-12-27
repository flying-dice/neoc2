// The tokens of a source with what is between them, for `syntax.cpp`. Also from `lute/luau/src/luau.cpp` of Lute 1.0.0, see
// the top of `syntax.cpp` for the license and the differences.

#pragma once

#include "Luau/Ast.h"
#include "Luau/Common.h"
#include "Luau/Cst.h"
#include "Luau/Location.h"
#include "Luau/ParseResult.h"

#include "lua.h"
#include "lualib.h"

#include "script_values.h"

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <string_view>
#include <tuple>
#include <utility>
#include <vector>

namespace
{

constexpr const char kSpanType[] = "span";

// Unlike Luau's lexer, this also starts a line after a `\r` alone, as in Lute 1.0.0. Tokens behind one then have other places in the
// source than in the tree.
static std::vector<size_t> computeLineOffsets(std::string_view content)
{
    std::vector<size_t> result{0};
    for (size_t i = 0; i < content.size(); i++)
    {
        if (content[i] == '\r' && i + 1 < content.size() && content[i + 1] == '\n')
            i++;
        if (content[i] == '\r' || content[i] == '\n')
            result.push_back(i + 1);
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

// As Lute does it: without the fraction, and 0 for what is no number. In the 32 bits also fits what is below 0. C++ defines nothing for
// a number that does not fit, so this one is an error.
static uint32_t checkSpanField(lua_State* L, int index, const char* name)
{
    if (lua_getfield(L, index, name) == LUA_TNIL)
        luaL_typeerror(L, index, kSpanType);
    double value = std::trunc(lua_tonumber(L, -1));
    if (!(value >= INT32_MIN && value <= INT32_MAX))
        luaL_argerror(L, index, "a place in a span is too large");
    lua_pop(L, 1);
    return static_cast<uint32_t>(static_cast<int32_t>(value));
}

static Span checkSpan(lua_State* L, int index)
{
    lua_checkstack(L, 1);

    if (!lua_istable(L, index))
        luaL_typeerror(L, index, kSpanType);

    return {
        checkSpanField(L, index, "beginLine"),
        checkSpanField(L, index, "beginColumn"),
        checkSpanField(L, index, "endLine"),
        checkSpanField(L, index, "endColumn"),
    };
}

static int ltSpan(lua_State* L)
{
    Span lhs = checkSpan(L, 1);
    Span rhs = checkSpan(L, 2);

    lua_checkstack(L, 1);
    lua_pushboolean(
        L,
        std::tie(lhs.beginLine, lhs.beginColumn, lhs.endLine, lhs.endColumn) < std::tie(rhs.beginLine, rhs.beginColumn, rhs.endLine, rhs.endColumn)
    );
    return 1;
}

static void pushSpanMetatable(lua_State* L)
{
    pushMetatable(
        L,
        kSpanType,
        [](lua_State* L)
        {
            lua_pushcfunction(L, ltSpan, "span.__lt");
            lua_setfield(L, -2, "__lt");
        }
    );
}

static void pushSpan(lua_State* L, const Span& span)
{
    lua_rawcheckstack(L, 2);

    lua_createtable(L, 0, 4);

    lua_pushinteger(L, span.beginLine);
    lua_setfield(L, -2, "beginLine");

    lua_pushinteger(L, span.beginColumn);
    lua_setfield(L, -2, "beginColumn");

    lua_pushinteger(L, span.endLine);
    lua_setfield(L, -2, "endLine");

    lua_pushinteger(L, span.endColumn);
    lua_setfield(L, -2, "endColumn");

    pushSpanMetatable(L);
    lua_setmetatable(L, -2);

    lua_setreadonly(L, -1, 1);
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
    // absolute index for the table where we're storing locals
    int localTableIndex;
    // See `allowOneRawString` in `syntax.cpp`.
    bool hasRawString = false;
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

    // For a tree that Lute 1.0.0 has no shape for, or crashes on. A token that Lute does not know is no such case: it is in the
    // whitespace between two others.
    [[noreturn]] void refuse(Luau::Position position)
    {
        luaL_error(L, "Lute has no shape for the syntax at %d:%d", int(position.line + 1), int(position.column + 1));
    }

    // How often the spaces and comments of a tree may have the whole source in them. Once is all that there is, but after a `\r` alone Lute can take
    // what is behind it again for each token. That would make a million tables of 6,000 letters.
    static constexpr size_t kMostRepeats = 10;
    size_t lengthOfTrivia = 0;

    // The source between two places. After a `\r` alone these can be wrong, and then Lute takes all up to the end, or crashes.
    std::string_view textBetween(Luau::Position begin, Luau::Position end)
    {
        size_t offset = lineOffsets[begin.line] + begin.column;
        if (offset > source.size())
            refuse(begin);
        std::string_view text = source.substr(offset, lineOffsets[end.line] + end.column - offset);
        lengthOfTrivia += text.size();
        if (lengthOfTrivia > kMostRepeats * source.size())
            luaL_error(L, "a '\\r' without a '\\n' repeats too much of the source at line %d", int(begin.line + 1));
        return text;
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

    void extractWhitespace(const Luau::Position& newPos, std::vector<Trivia>& result)
    {
        auto beginPosition = currentPosition;

        std::string_view trivia = textBetween(currentPosition, newPos);

        // Tokenize whitespace into smaller parts. Whitespace is separated by `\n` characters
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
    }

    std::vector<Trivia> extractTrivia(const Luau::Position& newPos)
    {
        // A place before the current one only comes from a token that is not where Lute puts it. One is the second `?` of `a??`, and one is whatever comes
        // behind a text that is longer than what the source has there.
        if (newPos <= currentPosition)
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
                extractWhitespace(comment->location.begin, result);

            std::string_view commentText = textBetween(comment->location.begin, comment->location.end);
            advancePosition(commentText);

            // The text has the `--` or `--[[` in it, as in Lute.
            auto kind = comment->type == Luau::Lexeme::Comment ? Trivia::SingleLineComment : Trivia::MultiLineComment;
            result.emplace_back(Trivia{kind, comment->location, commentText});
        }

        if (currentPosition < newPos)
            extractWhitespace(newPos, result);

        return result;
    }

    // How many of the trivia belong to the previous token, as its trailing trivia. The rest is leading trivia for the next token
    // The trailing trivia consists of all trivia up to and including the first whitespace with a '\n'. One in a comment does not count
    static size_t countTrailing(const std::vector<Trivia>& trivia)
    {
        for (size_t i = 0; i < trivia.size(); i++)
        {
            if (trivia[i].kind == Trivia::Whitespace && trivia[i].text.find('\n') != std::string::npos)
                return i + 1;
        }

        return trivia.size();
    }

    void serialize(Luau::Location location)
    {
        const auto& [begin, end] = location;
        pushSpan(L, {begin.line + 1, begin.column + 1, end.line + 1, end.column + 1});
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
        serializeNodePreamble(node, tag, kind, node->location);
    }

    void serializeNodePreamble(Luau::AstNode* node, const char* tag, const char* kind, Luau::Location location)
    {
        lua_rawcheckstack(L, 2);

        lua_pushstring(L, tag);
        lua_setfield(L, -2, "tag");

        lua_pushstring(L, kind);
        lua_setfield(L, -2, "kind");

        withLocation(location);
    }

    void serializeTrivia(const Trivia* trivia, size_t size)
    {
        lua_rawcheckstack(L, 3);
        lua_createtable(L, size, 0);

        for (size_t i = 0; i < size; i++)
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

            withLocation(trivia[i].location);

            lua_pushlstring(L, trivia[i].text.data(), trivia[i].text.size());
            lua_setfield(L, -2, "text");

            lua_rawseti(L, -2, i + 1);
        }
    }

    // For a text in quotes, the position is the one of the quote. As in Lute 1.0.0, it ends as if the quotes and the ends of
    // lines in it were not there. A script gets the same numbers from both.
    static Luau::Location locationOfToken(Luau::Position position, const char* text)
    {
        return {position, {position.line, position.column + static_cast<uint32_t>(strlen(text))}};
    }

    // For correct trivia computation, everything must end up going through here. After a text in quotes, the caller moves `currentPosition`
    // behind the quotes.
    void serializeToken(Luau::Position position, const char* text)
    {
        lua_rawcheckstack(L, 3);
        lua_createtable(L, 0, 5);

        const auto trivia = extractTrivia(position);
        size_t trailing = 0;
        if (lastTokenRef != LUA_NOREF)
        {
            trailing = countTrailing(trivia);

            completeLastToken(trivia.data(), trailing);
            lua_unref(L, lastTokenRef);
            lastTokenRef = LUA_NOREF;
        }
        serializeTrivia(trivia.data() + trailing, trivia.size() - trailing);
        LUAU_ASSERT(lua_istable(L, -2));
        lua_setfield(L, -2, "leadingTrivia");

        withLocation(locationOfToken(position, text));

        lua_pushstring(L, text);
        lua_setfield(L, -2, "text");
        advancePosition(text);

        lua_createtable(L, 0, 0);
        lua_setfield(L, -2, "trailingTrivia");

        lua_pushstring(L, "token");
        lua_setfield(L, -2, "kind");

        lastTokenRef = lua_ref(L, -1);
    }

private:
    void completeLastToken(const Trivia* trailing, size_t count)
    {
        // It has an empty table already.
        if (count == 0)
            return;

        lua_rawcheckstack(L, 1);
        lua_getref(L, lastTokenRef);
        LUAU_ASSERT(lua_istable(L, -1));

        serializeTrivia(trailing, count);
        lua_setfield(L, -2, "trailingTrivia");
        lua_pop(L, 1);
    }
};

} // namespace
