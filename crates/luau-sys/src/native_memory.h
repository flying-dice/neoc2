// Counts what Luau's own tools take for a script, such as its parser and compiler. That is not in the memory of the VM.
#pragma once

#include <cstddef>
#include <cstdint>
#include <new>

#include "lua.h"

// How the host counts it. Neither function may raise an error, or use `operator new`.
struct lute_NativeMemory
{
    // False if there cannot be as much more.
    bool (*take)(lua_State*, size_t size);
    void (*give_back)(lua_State*, size_t size);
};

// While this lives, what C++ takes on this thread counts for the host. If the host refuses, `operator new` throws
// `std::bad_alloc`, as if the system had no memory left. At the end, the host gets everything back.
class NativeMemory
{
public:
    NativeMemory(lua_State* L, lute_NativeMemory host);
    ~NativeMemory();
    NativeMemory(const NativeMemory&) = delete;
    NativeMemory& operator=(const NativeMemory&) = delete;

    bool take(size_t size);

    // Only if a living one on this thread has counted the block. All others are of somebody else.
    static void giveBack(uint64_t id, size_t size);

    // The one that counts on this thread, or null.
    static thread_local NativeMemory* current;

    // No other one ever has the same, and it is not 0.
    const uint64_t id;

private:
    lua_State* L;
    lute_NativeMemory host;
    NativeMemory* outer;
    size_t taken = 0;
};

// Raises the error of Luau for this.
[[noreturn]] void raiseOutOfMemory(lua_State* L);

// Runs what takes such memory for a script. All that it has made in C++ is gone when an error is raised.
template<typename F>
int withNativeMemory(lua_State* L, lute_NativeMemory host, F run)
{
    try
    {
        NativeMemory memory(L, host);
        return run(L);
    }
    catch (const std::bad_alloc&)
    {
        // Raised below, where this exception is gone, because the error is an exception too.
    }
    raiseOutOfMemory(L);
}
