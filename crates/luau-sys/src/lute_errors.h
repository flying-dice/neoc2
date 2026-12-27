// What Lute 1.0.0 says about a wrong source, for `syntax.cpp` and `compile.cpp`.
#pragma once

#include "Luau/Allocator.h"
#include "Luau/Lexer.h"
#include "Luau/Location.h"
#include "Luau/ParseResult.h"

#include "lualib.h"

#include <algorithm>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <string>
#include <string_view>
#include <vector>

// Gives Lute's text for an error where our Luau has another one. Each source needs one of these. It is quick for errors that come one behind the other.
class LuteErrors
{
public:
    explicit LuteErrors(std::string_view source)
        : source(source)
    {
    }

    std::string text(const Luau::Location& location, const char* message)
    {
        if (strcmp(message, "Malformed number") == 0)
        {
            // A number is on one line.
            std::string_view number = behind(location.begin).substr(0, location.end.column - location.begin.column);
            return ofNumber(std::string(number), message);
        }

        return withColumnOfAttribute(location.begin.line, message);
    }

private:
    std::string_view source;
    unsigned int line = 0;
    size_t startOfLine = 0;

    // For `@[native] local function`, our Luau gives the column of the `@`, and Luau 0.716 in Lute that of the name behind the bracket. The message
    // only has a column if this is on the same line.
    std::string withColumnOfAttribute(unsigned int lineOfError, const char* message)
    {
        static constexpr std::string_view beforeColumn = "(to close 'function' at column ";
        std::string_view text = message;
        size_t start = text.find(beforeColumn);
        if (start != std::string_view::npos)
        {
            start += beforeColumn.size();
            size_t end = text.find(')', start);
            unsigned int column = strtoul(message + start, nullptr, 10) - 1;
            std::string_view function = behind({lineOfError, column});
            if (function.substr(0, 2) == "@[" && end != std::string_view::npos)
            {
                return std::string(text.substr(0, start)) + std::to_string(column + 3 + columnOfFirstToken(function.substr(2))) +
                    std::string(text.substr(end));
            }
        }
        return message;
    }

    static unsigned int columnOfFirstToken(std::string_view text)
    {
        Luau::Allocator allocator;
        Luau::AstNameTable names(allocator);
        Luau::Lexer lexer(text.data(), text.size(), names);
        lexer.setSkipComments(true);
        return lexer.next().location.begin.column;
    }

    std::string_view behind(Luau::Position position)
    {
        if (position.line < line)
        {
            line = 0;
            startOfLine = 0;
        }
        for (; line < position.line; line++)
            startOfLine = source.find('\n', startOfLine) + 1;
        return source.substr(std::min(startOfLine + position.column, source.size()));
    }

    static std::string ofNumber(std::string digits, const char* message);
};

// Luau 0.716 in Lute has whole numbers of 64 bits, such as `1i`, and errors of their own for them. Luau took them out again in 0.747, so
// for ours each is a malformed number. This gives the error of Lute for one that is wrong there too. A right one stays an error.
inline std::string LuteErrors::ofNumber(std::string digits, const char* message)
{
    digits.erase(std::remove(digits.begin(), digits.end(), '_'), digits.end());
    if (digits.empty() || digits.back() != 'i')
        return message;
    digits.pop_back();

    int base = 10;
    if (digits.size() >= 2 && digits[0] == '0' && strchr("xXbB", digits[1]))
    {
        base = (digits[1] | ' ') == 'x' ? 16 : 2;
        digits.erase(0, 2);
    }
    const char* allowed = base == 16 ? "0123456789abcdefABCDEF" : base == 2 ? "01" : "0123456789";
    if (digits.empty() || digits.find_first_not_of(allowed) != std::string::npos)
        return "Malformed integer";

    // The other two can have all 64 bits, for a number below 0.
    uint64_t largest = base == 10 ? INT64_MAX : UINT64_MAX;
    uint64_t value = 0;
    for (char digit : digits)
    {
        unsigned int amount = digit <= '9' ? digit - '0' : (digit | ' ') - 'a' + 10;
        if (value > (largest - amount) / base)
            return "Integer overflow";
        value = value * base + amount;
    }
    return message;
}

// As in Luau's type checker, which is not part of neoc.
inline std::string toString(const Luau::Position& position)
{
    return "(" + std::to_string(position.line) + ", " + std::to_string(position.column) + ")";
}

// Raises one Luau error with all of these, in Lute's words. Without any it does nothing.
inline void raiseErrors(lua_State* L, std::string_view source, const std::vector<Luau::ParseError>& errors)
{
    if (errors.empty())
        return;

    LuteErrors inLute(source);
    std::string message;
    for (const Luau::ParseError& error : errors)
    {
        const Luau::Location& location = error.getLocation();
        message += toString(location.begin) + " - " + toString(location.end) + ": " + inLute.text(location, error.what()) + "\n";
    }
    luaL_error(L, "parsing failed:\n%s", message.c_str());
}
