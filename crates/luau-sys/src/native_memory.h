// Counts what Luau's parser, compiler and type checker take, which is not in the memory of the VM.
#pragma once

#include <cstddef>
#include <new>

#include "lua.h"

// While this lives, what C++ takes on this thread counts for the VM: it asks the allocator of the VM for as much, and gives that
// back at the end. If the allocator refuses, `operator new` throws `std::bad_alloc`, as if the system had no memory left.
class NativeMemory
{
public:
    explicit NativeMemory(lua_State* L);
    ~NativeMemory();
    NativeMemory(const NativeMemory&) = delete;
    NativeMemory& operator=(const NativeMemory&) = delete;

    bool grow(size_t size);
    void shrink(size_t size);

    // The one that counts on this thread, or null.
    static thread_local NativeMemory* current;

private:
    struct Reserved
    {
        Reserved* next;
        size_t size;
    };

    bool reserve(size_t size);

    lua_Alloc allocate;
    void* allocator;
    NativeMemory* outer;
    // Nothing uses this memory, so most systems only give its addresses.
    Reserved* reserved = nullptr;
    size_t reservedSize = 0;
    size_t used = 0;
};

// Raises the error of Luau for this.
[[noreturn]] void raiseOutOfMemory(lua_State* L);

// Runs what takes such memory for a script. All that it has made in C++ is gone when an error is raised.
template<typename F>
int withNativeMemory(lua_State* L, F run)
{
    try
    {
        NativeMemory memory(L);
        return run(L);
    }
    catch (const std::bad_alloc&)
    {
        // Raised below, where this exception is gone, because the error is an exception too.
    }
    raiseOutOfMemory(L);
}
