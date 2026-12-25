// The type of `lua_Callbacks::interrupt` in our copy of lua.h, which build.rs makes.
//
// Another thread sets `interrupt` while Luau runs. Luau allows that, but reads an ordinary pointer, which C++ calls a
// data race. So we read and write it atomically, with the same machine code:
// decisions/2026-12-25-stop-a-script-at-its-limits.md
#pragma once

#ifdef _MSC_VER
#include <intrin.h>

static_assert(sizeof(void*) == 8, "the functions used below take 64 bits");
#endif

struct lua_State;

// Not a `std::atomic`, which needs a constructor: Luau makes its state from raw memory without one. For Microsoft's
// compiler, these are the functions that its own `std::atomic` uses.
struct AtomicInterrupt
{
    using Function = void (*)(lua_State*, int);

    Function function;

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
        return *this = Function(other);
    }

    // Luau also assigns lambdas, which convert to this.
    AtomicInterrupt& operator=(Function value)
    {
#ifdef _MSC_VER
        __iso_volatile_store64(reinterpret_cast<__int64 volatile*>(&function), reinterpret_cast<__int64>(value));
#else
        __atomic_store_n(&function, value, __ATOMIC_RELAXED);
#endif
        return *this;
    }

    operator Function() const
    {
#ifdef _MSC_VER
        return reinterpret_cast<Function>(__iso_volatile_load64(reinterpret_cast<__int64 const volatile*>(&function)));
#else
        return __atomic_load_n(&function, __ATOMIC_RELAXED);
#endif
    }
};
