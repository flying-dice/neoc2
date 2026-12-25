// Counts what Luau's own tools take for a script, such as its parser and compiler. That is not in the memory of the VM.
#pragma once

#include <cstddef>
#include <new>

#include "lua.h"

// While this lives, what C++ takes on this thread counts for the VM: it asks the allocator of the VM for as much, and gives that
// back at the end. If the allocator refuses, `operator new` throws `std::bad_alloc`, as if the system had no memory left.
//
// What the VM itself takes and gives back meanwhile does not count here, also if its allocator uses `operator new`.
//
// Meanwhile the VM has an allocator of this class, whose data is not that of the host. The host's is back at the end.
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
        // Without this header.
        size_t size;

        size_t sizeOfBlock() const
        {
            return sizeof(Reserved) + size;
        }
    };

    // The allocator of the VM while this lives.
    static void* allocateForVm(void* data, void* block, size_t oldSize, size_t newSize);

    // Asks the allocator that the VM had before. If another one of these lives for the VM, that is its `allocateForVm`.
    void* askVm(void* block, size_t oldSize, size_t newSize);
    bool reserve(size_t size);
    void giveBackUnused();

    lua_State* L;
    NativeMemory* outer;
    // What the VM had before, and gets back.
    lua_Alloc previousAllocator;
    void* previousData;
    // The last one asked for is the first. Nothing uses this memory, so most systems only give its addresses.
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
