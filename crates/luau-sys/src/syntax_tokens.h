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

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <string_view>
#include <tuple>
#include <unordered_set>
#include <utility>
#include <vector>

namespace
{

constexpr const char kSpace[] = " \t\r\n\v\f;";
constexpr const char kSpanType[] = "span";

// The lines as Luau's lexer counts them. Lute also starts one after a `\r` alone, and then reads tokens at wrong places.
static std::vector<size_t> computeLineOffsets(std::string_view content)
{
    std::vector<size_t> result{0};
    for (size_t i = 0; i < content.size(); i++)
        if (content[i] == '\n')
            result.push_back(i + 1);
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

static uint32_t checkSpanField(lua_State* L, int index, const char* name)
{
    int type = lua_getfield(L, index, name);
    if (type == LUA_TNIL)
        luaL_typeerror(L, index, kSpanType);
    double value = lua_tonumber(L, -1);
    if (type != LUA_TNUMBER || !(value >= 0 && value <= UINT32_MAX) || value != std::floor(value))
        luaL_argerror(L, index, "a place in a span must be a whole number");
    lua_pop(L, 1);
    return static_cast<uint32_t>(value);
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

// Leaves the metatable of a type, which `fill` completes the first time. Only then does the registry get it: a script can
// catch it if memory runs out before, and must not find half of one later.
template<typename F>
static void pushMetatable(lua_State* L, const char* type, F fill)
{
    lua_rawcheckstack(L, 3);

    if (lua_getfield(L, LUA_REGISTRYINDEX, type) != LUA_TNIL)
        return;
    lua_pop(L, 1);
    lua_createtable(L, 0, 2);
    fill(L);
    lua_setreadonly(L, -1, 1);
    lua_pushvalue(L, -1);
    lua_setfield(L, LUA_REGISTRYINDEX, type);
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

    lua_pushunsigned(L, span.beginLine);
    lua_setfield(L, -2, "beginLine");

    lua_pushunsigned(L, span.beginColumn);
    lua_setfield(L, -2, "beginColumn");

    lua_pushunsigned(L, span.endLine);
    lua_setfield(L, -2, "endLine");

    lua_pushunsigned(L, span.endColumn);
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
    // Places in the source with a character that is neither space nor comment, but is not in the tree on purpose.
    // `extractWhitespace` lets these pass between two tokens.
    std::unordered_set<size_t> offsetsAllowedInTrivia;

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

    // Lute 1.0.0 leaves out what it does not know, or crashes. Every token goes through `serializeUncheckedToken`, which
    // looks at what is before it, and all but those in quotes through `serializeToken`, which looks at their text. So what is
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

    void extractWhitespace(const Luau::Position& newPos, std::vector<Trivia>& result)
    {
        auto beginPosition = currentPosition;

        LUAU_ASSERT(currentPosition < newPos);
        size_t startOffset = offsetOf(currentPosition);
        size_t endOffset = offsetOf(newPos);

        std::string_view trivia = source.substr(startOffset, endOffset - startOffset);
        // Lute has semicolons between statements in the whitespace too.
        for (size_t i = trivia.find_first_not_of(kSpace); i != std::string_view::npos; i = trivia.find_first_not_of(kSpace, i + 1))
            if (offsetsAllowedInTrivia.count(startOffset + i) == 0)
                refuse(currentPosition);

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
        LUAU_ASSERT(currentPosition == newPos);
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
                extractWhitespace(comment->location.begin, result);

            size_t startOffset = offsetOf(comment->location.begin);
            size_t endOffset = offsetOf(comment->location.end);

            // The parser stops behind an expression, and so does not say this itself.
            if (comment->type == Luau::Lexeme::BrokenComment)
                luaL_error(L, "the comment at %d:%d has no end", int(comment->location.begin.line + 1), int(comment->location.begin.column + 1));

            std::string_view commentText = source.substr(startOffset, endOffset - startOffset);

            // TODO: advancePosition is more of a debug check - we can probably just set currentPosition directly here
            advancePosition(commentText);
            LUAU_ASSERT(currentPosition == comment->location.end);

            // TODO: currently the text includes the `--` / `--[[` characters, should it?
            auto kind = comment->type == Luau::Lexeme::Comment ? Trivia::SingleLineComment : Trivia::MultiLineComment;
            result.emplace_back(Trivia{kind, comment->location, commentText});
        }

        if (currentPosition < newPos)
            extractWhitespace(newPos, result);

        LUAU_ASSERT(currentPosition == newPos);

        return result;
    }

    // How many of the trivia belong to the previous token, as its trailing trivia. The rest is leading trivia for the next token
    // The trailing trivia consists of all trivia up to and including the first '\n' character seen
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
        lua_rawcheckstack(L, 2);

        lua_pushstring(L, tag);
        lua_setfield(L, -2, "tag");

        lua_pushstring(L, kind);
        lua_setfield(L, -2, "kind");

        withLocation(node->location);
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

    // For correct trivia computation, everything must end up going through `serializeUncheckedToken`. This also compares the
    // text with the source.
    void serializeToken(Luau::Position position, const char* text)
    {
        if (source.substr(offsetOf(position), strlen(text)) != text)
            refuse(position);
        serializeUncheckedToken(position, text);
    }

    // For what is inside of quotes, where the position is the one of the quote. As in Lute 1.0.0, the location of the token
    // ends as if the quotes and the ends of lines in it were not there. A script gets the same numbers from both.
    void serializeUncheckedToken(Luau::Position position, const char* text)
    {
        lua_rawcheckstack(L, 3);
        lua_createtable(L, 0, 5);

        const auto trivia = extractTrivia(position);
        size_t trailing = 0;
        if (lastTokenRef != LUA_NOREF)
        {
            trailing = countTrailing(trivia);

            lua_getref(L, lastTokenRef);
            LUAU_ASSERT(lua_istable(L, -1));

            serializeTrivia(trivia.data(), trailing);
            lua_setfield(L, -2, "trailingTrivia");
            lua_pop(L, 1);
            lua_unref(L, lastTokenRef);
            lastTokenRef = LUA_NOREF;
        }
        serializeTrivia(trivia.data() + trailing, trivia.size() - trailing);
        LUAU_ASSERT(lua_istable(L, -2));
        lua_setfield(L, -2, "leadingTrivia");

        size_t textLength = strlen(text);

        Luau::Position endPosition{position.line, position.column + static_cast<uint32_t>(textLength)};
        withLocation(Luau::Location{position, endPosition});

        lua_pushlstring(L, text, textLength);
        lua_setfield(L, -2, "text");
        advancePosition(text);

        lua_createtable(L, 0, 0);
        lua_setfield(L, -2, "trailingTrivia");

        lua_pushstring(L, "token");
        lua_setfield(L, -2, "kind");

        lastTokenRef = lua_ref(L, -1);
    }

    // Gives the last token all that is left of the source.
    void finish()
    {
        size_t line = lineOffsets.size() - 1;
        const auto trivia = extractTrivia(Luau::Position(line, source.size() - lineOffsets[line]));

        lua_rawcheckstack(L, 1);
        lua_getref(L, lastTokenRef);
        serializeTrivia(trivia.data(), trivia.size());
        lua_setfield(L, -2, "trailingTrivia");
        lua_pop(L, 1);
    }
};

} // namespace
