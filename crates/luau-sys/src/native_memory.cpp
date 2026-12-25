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
    // The allocator can use `operator new` itself, and must not come back here.
    current = nullptr;
    while (reserved)
    {
        Reserved* next = reserved->next;
        allocate(allocator, reserved, reserved->size, 0);
        reserved = next;
    }
    current = outer;
}

bool NativeMemory::reserve(size_t size)
{
    current = nullptr;
    auto block = static_cast<Reserved*>(allocate(allocator, nullptr, 0, sizeof(Reserved) + size));
    current = this;
    if (!block)
        return false;
    *block = {reserved, sizeof(Reserved) + size};
    reserved = block;
    reservedSize += size;
    return true;
}

bool NativeMemory::grow(size_t size)
{
    // So that this does not ask for each small piece.
    constexpr size_t kSmallest = size_t(1) << 20;

    size_t missing = used + size > reservedSize ? used + size - reservedSize : 0;
    // The VM can have less left than that, and still enough.
    if (missing > 0 && !(missing < kSmallest && reserve(kSmallest)) && !reserve(missing))
        return false;
    used += size;
    return true;
}

void NativeMemory::shrink(size_t size)
{
    // Only what was taken here is given back here: Luau's functions free nothing of their caller, and the values of a VM have no
    // memory of C++. If one ever did, the count would be too low by that, and not wrap.
    used -= std::min(used, size);
}

[[noreturn]] void raiseOutOfMemory(lua_State* L)
{
    luaD_throw(L, LUA_ERRMEM);
}

// These take the place of those of C++. Nothing changes where no `NativeMemory` lives. The throwing `new` and the `delete`
// without a size would do, because the others of the C++ library call them. But Valgrind has its own for that library, also with the option in `.gitlab-ci.yml`, and
// would see memory from one that is given back to the other.

void* operator new(size_t size)
{
    void* block = malloc(std::max(size, size_t(1)));
    if (!block)
        throw std::bad_alloc();
    NativeMemory* memory = NativeMemory::current;
    if (memory && !memory->grow(usableSize(block)))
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
        memory->shrink(usableSize(block));
    free(block);
}
