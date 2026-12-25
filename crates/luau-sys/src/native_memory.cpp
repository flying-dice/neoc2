#include "native_memory.h"

#include <algorithm>
#include <cstdlib>

#if defined(__APPLE__)
#include <malloc/malloc.h>
#else
#include <malloc.h>
#endif

#include "ldo.h"

namespace
{

size_t sizeOf(void* block)
{
#if defined(__APPLE__)
    return malloc_size(block);
#elif defined(_WIN32)
    return _msize(block);
#else
    return malloc_usable_size(block);
#endif
}

} // namespace

thread_local NativeMemory* NativeMemory::current = nullptr;

NativeMemory::NativeMemory(lua_State* L)
    : allocate(lua_getallocf(L, &allocator))
    , outer(current)
{
    current = this;
}

NativeMemory::~NativeMemory()
{
    current = outer;
    while (reserved)
    {
        Reserved* next = reserved->next;
        allocate(allocator, reserved, reserved->size, 0);
        reserved = next;
    }
}

bool NativeMemory::grow(size_t size)
{
    // So that this does not ask for each small piece.
    constexpr size_t kSmallest = size_t(1) << 20;

    size_t missing = used + size > reservedSize ? used + size - reservedSize : 0;
    if (missing > 0)
    {
        size_t more = std::max(missing, kSmallest);
        auto block = static_cast<Reserved*>(allocate(allocator, nullptr, 0, sizeof(Reserved) + more));
        if (!block)
            return false;
        *block = {reserved, sizeof(Reserved) + more};
        reserved = block;
        reservedSize += more;
    }
    used += size;
    return true;
}

void NativeMemory::shrink(size_t size)
{
    // It can be from before this counted.
    used -= std::min(used, size);
}

[[noreturn]] void raiseOutOfMemory(lua_State* L)
{
    luaD_throw(L, LUA_ERRMEM);
}

// These take the place of those of C++. Nothing changes where no `NativeMemory` lives. The first and the last would do, because
// the others of the C++ library call them. But Valgrind has its own for that library, also with the option in `.gitlab-ci.yml`, and
// would see memory from one that is given back to the other.

void* operator new(size_t size)
{
    void* block = malloc(std::max(size, size_t(1)));
    if (!block)
        throw std::bad_alloc();
    NativeMemory* memory = NativeMemory::current;
    if (memory && !memory->grow(sizeOf(block)))
    {
        free(block);
        throw std::bad_alloc();
    }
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
    if (NativeMemory* memory = NativeMemory::current; memory && block)
        memory->shrink(sizeOf(block));
    free(block);
}
