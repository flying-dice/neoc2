#include "native_memory.h"

#include <algorithm>
#include <cstdlib>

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

} // namespace

thread_local NativeMemory* NativeMemory::current = nullptr;

NativeMemory::NativeMemory(lua_State* L)
    : L(L)
    , outer(current)
    , replaced(L->global->frealloc)
    , allocate(replaced)
    , data(L->global->ud)
{
    for (NativeMemory* other = outer; other && allocate == allocateForVm; other = other->outer)
        if (other->L->global == L->global)
            allocate = other->allocate;
    // Not its data, by which others know the VM.
    L->global->frealloc = allocateForVm;
    current = this;
}

NativeMemory::~NativeMemory()
{
    used = 0;
    giveBackUnused();
    L->global->frealloc = replaced;
    current = outer;
}

void* NativeMemory::allocateForVm(void* data, void* block, size_t oldSize, size_t newSize)
{
    NativeMemory* memory = current;
    while (memory->data != data)
        memory = memory->outer;
    // So that what is reserved and not used yet is not missing in the VM.
    if (newSize > oldSize)
        memory->giveBackUnused();
    return memory->askVm(block, oldSize, newSize);
}

void* NativeMemory::askVm(void* block, size_t oldSize, size_t newSize)
{
    NativeMemory* counting = current;
    current = nullptr;
    void* result = allocate(data, block, oldSize, newSize);
    current = counting;
    return result;
}

bool NativeMemory::reserve(size_t size)
{
    auto block = static_cast<Reserved*>(askVm(nullptr, 0, sizeof(Reserved) + size));
    if (!block)
        return false;
    *block = {reserved, size};
    reserved = block;
    reservedSize += size;
    return true;
}

void NativeMemory::giveBackUnused()
{
    while (reserved && reservedSize - used >= reserved->size)
    {
        Reserved* next = reserved->next;
        reservedSize -= reserved->size;
        askVm(reserved, sizeof(Reserved) + reserved->size, 0);
        reserved = next;
    }
    size_t unused = reservedSize - used;
    if (unused == 0)
        return;
    size_t size = reserved->size - unused;
    // Luau counts on it that memory can always be made smaller, but it can move.
    if (void* smaller = askVm(reserved, sizeof(Reserved) + reserved->size, sizeof(Reserved) + size))
    {
        reserved = static_cast<Reserved*>(smaller);
        reserved->size = size;
        reservedSize = used;
    }
}

bool NativeMemory::grow(size_t size)
{
    // So that this does not ask for each small piece.
    constexpr size_t kUsual = size_t(1) << 16;

    if (used + size > reservedSize)
    {
        size_t missing = used + size - reservedSize;
        // The VM can have less left than usual, and still enough.
        bool isReserved = missing < kUsual && reserve(kUsual);
        if (!isReserved && !reserve(missing))
            return false;
    }
    used += size;
    return true;
}

void NativeMemory::shrink(size_t size)
{
    // Luau's tools free nothing of their caller, and what the VM frees does not get here. If something else ever did, the count
    // would be too low by that, and not wrap.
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
