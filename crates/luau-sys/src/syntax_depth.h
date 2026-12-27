// How deep a tree may be, for `syntax.cpp`, for Luau's compiler in `compile.cpp`, and for its type checker in `types.cpp`.
#pragma once

#include "Luau/Ast.h"

#include "lua.h"
#include "lualib.h"

// Luau's parser limits how deep groups and operators can each be, but not both together. What goes through a tree calls
// itself for each level, so one that is too deep would overflow the stack.
struct DepthLimiter : Luau::AstVisitor
{
    // Three times as deep as Luau lets one kind of syntax be: its `LuauRecursionLimit` is 1000.
    // A thread that runs scripts has the stack for it, see `Vm::STACK_SIZE` in the crate `luau-vm`.
    static constexpr int kLimit = 3000;

    int depth = 0;
    // Nothing tells a visitor that it leaves a node. So the first call of `visit` for a node visits it a second time, which
    // goes on to what is in it, and has seen all of that when it is back.
    Luau::AstNode* entered = nullptr;
    Luau::AstNode* tooDeep = nullptr;

    bool visit(Luau::AstNode* node) override
    {
        if (node == entered)
        {
            entered = nullptr;
            return true;
        }
        if (depth == kLimit)
            tooDeep = node;
        if (tooDeep)
            return false;
        depth++;
        entered = node;
        node->visit(this);
        depth--;
        return false;
    }

    // Types are left out if this does not ask for them.
    bool visit(Luau::AstType* node) override
    {
        return visit(static_cast<Luau::AstNode*>(node));
    }

    bool visit(Luau::AstTypePack* node) override
    {
        return visit(static_cast<Luau::AstNode*>(node));
    }
};

// The first node that is too deep, or null.
inline Luau::AstNode* findTooDeep(Luau::AstNode* root)
{
    DepthLimiter limiter;
    root->visit(&limiter);
    return limiter.tooDeep;
}

// Raises an error for a tree that is too deep. Call it before anything else goes through the tree.
inline void checkDepth(lua_State* L, Luau::AstNode* root)
{
    if (Luau::AstNode* tooDeep = findTooDeep(root))
        luaL_error(L, "the syntax at line %d is nested too deeply", int(tooDeep->location.begin.line + 1));
}
