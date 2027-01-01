// Where a source uses the global `require`, as Luau's own parser sees it.

#include "Luau/Ast.h"
#include "Luau/ParseResult.h"
#include "Luau/Parser.h"

#include "lute.h"
#include "syntax_depth.h"

#include <cstddef>
#include <new>
#include <string_view>
#include <vector>

namespace
{

constexpr std::string_view kName = "require";

struct GlobalRequires final : Luau::AstVisitor
{
    std::string_view source;
    unsigned char* marks;
    std::vector<size_t> lineStarts{0};
    bool isOutside = false;

    GlobalRequires(std::string_view source, unsigned char* marks)
        : source(source)
        , marks(marks)
    {
        for (size_t i = 0; i < source.size(); i++)
            if (source[i] == '\n')
                lineStarts.push_back(i + 1);
    }

    bool visit(Luau::AstExprGlobal* node) override
    {
        if (node->name != kName.data())
            return false;
        // A column counts bytes.
        Luau::Position begin = node->location.begin;
        size_t at = begin.line < lineStarts.size() ? lineStarts[begin.line] + begin.column : source.size();
        if (at < source.size() && source.substr(at, kName.size()) == kName)
            marks[at] = 1;
        else
            isOutside = true;
        return false;
    }

    // `AstVisitor` skips types, but `typeof(require("./pears"))` is one.
    bool visit(Luau::AstType*) override
    {
        return true;
    }

    bool visit(Luau::AstTypePack*) override
    {
        return true;
    }
};

} // namespace

extern "C" const char* find_global_requires(const char* source, size_t size, unsigned char* marks)
{
    try
    {
        Luau::Allocator allocator;
        Luau::AstNameTable names(allocator);
        Luau::ParseResult result = Luau::Parser::parse(source, size, names, allocator);
        if (!result.errors.empty() || !result.root)
            return "the source has a syntax error";
        if (findTooDeep(result.root))
            return "the syntax is nested too deeply";

        GlobalRequires finder({source, size}, marks);
        result.root->visit(&finder);
        return finder.isOutside ? "Luau gave a place outside the source" : nullptr;
    }
    catch (const std::bad_alloc&)
    {
        return "not enough memory";
    }
    catch (...)
    {
        return "Luau could not read the source";
    }
}
