// Counts what Luau's own tools take for a script, such as its parser and compiler. That is not in the memory of the VM.
#pragma once

#include <cstddef>
#include <new>
#include <optional>

#include "lua.h"

// How the host counts it. Neither function may raise an error, or use `operator new`.
struct lute_NativeMemory
{
    // False if there cannot be as much more.
    bool (*take)(lua_State*, size_t size);
    void (*give_back)(lua_State*, size_t size);
};

// The blocks that C++ has from `operator new`, by their addresses. Its own memory comes from `malloc`: a map of the
// standard library would call `operator new` from inside itself, and grow before anybody has asked the host for it.
class Blocks
{
public:
    Blocks() = default;
    ~Blocks();
    Blocks(const Blocks&) = delete;
    Blocks& operator=(const Blocks&) = delete;

    // What the table itself takes.
    size_t bytesOfTable() const;

    // What a larger table takes, which one more block needs, or 0 if there is room.
    size_t bytesOfLargerTable() const;

    // To that size. False if there is no memory for it.
    bool grow();

    // There must be room.
    void add(void* block, size_t size);

    // The size of the block that is gone now, or nothing if it is not here.
    std::optional<size_t> remove(void* block);

private:
    struct Entry
    {
        // Null in one that is free.
        void* block;
        size_t size;
    };

    size_t placeFor(void* block) const;
    // In entries, as `capacity`.
    size_t nextCapacity() const;

    // A block is at the place for its address, or behind that with none free between them.
    Entry* entries = nullptr;
    // A power of 2, or 0. At least half of them are free.
    size_t capacity = 0;
    size_t count = 0;
};

// While this lives, what C++ takes on this thread counts for the host. If the host refuses, `operator new` throws
// `std::bad_alloc`, as if the system had no memory left. At the end, the host gets everything back.
//
// For that, `native_memory.cpp` replaces `operator new` and `operator delete` of the whole program. On a thread without one of
// these they only call `malloc` and `free`.
class NativeMemory
{
public:
    NativeMemory(lua_State* L, lute_NativeMemory host);
    ~NativeMemory();
    NativeMemory(const NativeMemory&) = delete;
    NativeMemory& operator=(const NativeMemory&) = delete;

    // A block that counts, if one of these lives on this thread, and else one of `malloc`. Null without memory for it.
    static void* allocateOnThread(size_t size);

    // Gives the size of a block back to the host. Call it before `free`, and for a new block whose address another thread may have freed.
    // Does nothing for a block that is not counted on this thread.
    static void removeFromActiveScopes(void* block);

private:
    // The one that counts on this thread, or null.
    static thread_local NativeMemory* current;

    // The host is asked before the system.
    void* allocate(size_t size);
    bool take(size_t size);
    void giveBack(size_t size);
    bool makeRoomForBlock();

    lua_State* L;
    lute_NativeMemory host;
    NativeMemory* outer;
    Blocks blocks;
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
