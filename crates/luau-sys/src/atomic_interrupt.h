// The type of `lua_Callbacks::interrupt` in our copy of lua.h, which build.rs makes.
//
// Another thread sets `interrupt` while Luau runs. Luau allows that, but reads an ordinary pointer, which C++ calls a
// data race. So we read and write it atomically, with the same machine code:
// decisions/2026-12-25-stop-a-script-at-its-limits.md
#pragma once

#include <atomic>

struct lua_State;

struct AtomicInterrupt
{
    using Function = void (*)(lua_State*, int);

    std::atomic<Function> function;

    // Luau makes its state from raw memory, without a constructor, so this one must do nothing.
    AtomicInterrupt() = default;

    AtomicInterrupt(Function function)
        : function(function)
    {
    }

    AtomicInterrupt(const AtomicInterrupt& other)
        : function(other)
    {
    }

    AtomicInterrupt& operator=(const AtomicInterrupt& other)
    {
        function.store(other, std::memory_order_relaxed);
        return *this;
    }

    operator Function() const
    {
        return function.load(std::memory_order_relaxed);
    }
};
