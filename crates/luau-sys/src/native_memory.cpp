#include "native_memory.h"

#include <atomic>
#include <cstdlib>
#include <cstring>
#include <limits>

#if defined(__APPLE__)
#include <malloc/malloc.h>
#else
#include <malloc.h>
#endif

#include "ldo.h"
#include "lstate.h"

namespace
{

// What it takes, which can be more than was asked for.
size_t usableSize(void* block)
{
#if defined(__APPLE__)
    return malloc_size(block);
#elif defined(_WIN32)
    return _msize(block);
#else
    return malloc_usable_size(block);
#endif
}

// Each block has the `id` of the one that has counted it, or 0. It is at the end, so that `free` takes the block as it is, also from a
// part of the program with an `operator new` of its own. Such a block has anything there, which is no `id` of a living one.
char* placeOfId(void* block, size_t size)
{
    // `volatile` hides from the compiler how much was asked for, because this can be behind that. The C library allows it.
    void* volatile hidden = block;
    return static_cast<char*>(hidden) + size - sizeof(uint64_t);
}

uint64_t newId()
{
    // Unlike a small number, this is hardly the end of anything else.
    static std::atomic<uint64_t> next{0x9e3779b97f4a7c15};
    return next.fetch_add(1, std::memory_order_relaxed);
}

} // namespace

thread_local NativeMemory* NativeMemory::current = nullptr;

NativeMemory::NativeMemory(lua_State* L, lute_NativeMemory host)
    : id(newId())
    , L(L)
    , host(host)
    , outer(current)
{
    current = this;
}

NativeMemory::~NativeMemory()
{
    current = outer;
    host.give_back(L, taken);
}

bool NativeMemory::take(size_t size)
{
    if (!host.take(L, size))
        return false;
    taken += size;
    return true;
}

void NativeMemory::giveBack(uint64_t id, size_t size)
{
    for (NativeMemory* memory = current; memory; memory = memory->outer)
    {
        if (memory->id != id)
            continue;
        memory->taken -= size;
        memory->host.give_back(memory->L, size);
        return;
    }
}

[[noreturn]] void raiseOutOfMemory(lua_State* L)
{
    luaD_throw(L, LUA_ERRMEM);
}

// These take the place of those of C++. The throwing `new` and the `delete` without a size would do, because the others of the
// C++ library call them. But Valgrind has its own for that library, also with the option in `.gitlab-ci.yml`, and would see
// memory from one that is given back to the other.

void* operator new(size_t size)
{
    if (size > std::numeric_limits<size_t>::max() - sizeof(uint64_t))
        throw std::bad_alloc();
    void* block = malloc(size + sizeof(uint64_t));
    if (!block)
        throw std::bad_alloc();
    size_t usable = usableSize(block);
    NativeMemory* memory = NativeMemory::current;
    if (memory && !memory->take(usable))
    {
        free(block);
        throw std::bad_alloc();
    }
    uint64_t id = memory ? memory->id : 0;
    memcpy(placeOfId(block, usable), &id, sizeof(id));
    return block;
}

void* operator new(size_t size, const std::nothrow_t&) noexcept
{
    try
    {
        return operator new(size);
    }
    catch (const std::bad_alloc&)
    {
        return nullptr;
    }
}

void operator delete(void* block, size_t) noexcept
{
    operator delete(block);
}

void operator delete(void* block) noexcept
{
    if (NativeMemory::current && block)
    {
        size_t usable = usableSize(block);
        if (usable >= sizeof(uint64_t))
        {
            uint64_t id;
            memcpy(&id, placeOfId(block, usable), sizeof(id));
            NativeMemory::giveBack(id, usable);
        }
    }
    free(block);
}
