#include "native_memory.h"

#include <algorithm>
#include <cstdint>
#include <cstdlib>
#include <utility>

#include "ldo.h"
#include "lstate.h"

Blocks::~Blocks()
{
    free(entries);
}

size_t Blocks::bytesOfTable() const
{
    return capacity * sizeof(Entry);
}

size_t Blocks::bytesOfLargerTable() const
{
    return (count + 1) * 2 <= capacity ? 0 : nextCapacity() * sizeof(Entry);
}

size_t Blocks::nextCapacity() const
{
    constexpr size_t kFirst = 64;

    return std::max(kFirst, capacity * 2);
}

size_t Blocks::placeFor(void* block) const
{
    // Fibonacci hashing: the number is 2^64 divided by the golden ratio. The low bits of addresses are all the same, and the
    // product has a mix of all bits in its upper half.
    uint64_t mixed = uint64_t(reinterpret_cast<uintptr_t>(block)) * 0x9e3779b97f4a7c15;
    return size_t(mixed >> 32) & (capacity - 1);
}

bool Blocks::grow()
{
    size_t newCapacity = nextCapacity();
    auto larger = static_cast<Entry*>(calloc(newCapacity, sizeof(Entry)));
    if (!larger)
        return false;
    Entry* before = std::exchange(entries, larger);
    size_t capacityBefore = std::exchange(capacity, newCapacity);
    count = 0;
    for (size_t i = 0; i < capacityBefore; i++)
        if (before[i].block)
            add(before[i].block, before[i].size);
    free(before);
    return true;
}

void Blocks::add(void* block, size_t size)
{
    size_t place = placeFor(block);
    while (entries[place].block)
        place = (place + 1) & (capacity - 1);
    entries[place] = {block, size};
    count++;
}

std::optional<size_t> Blocks::remove(void* block)
{
    if (count == 0)
        return std::nullopt;
    size_t mask = capacity - 1;
    size_t place = placeFor(block);
    while (entries[place].block != block)
    {
        if (!entries[place].block)
            return std::nullopt;
        place = (place + 1) & mask;
    }
    size_t size = entries[place].size;
    // A search starts at the own place of a block, goes on around the end of the table, and stops at a free one. So each block for
    // which the free one is on that way moves there: those that are at least as far from their own place as from the free one.
    for (size_t next = (place + 1) & mask; entries[next].block; next = (next + 1) & mask)
    {
        size_t distance = (next - placeFor(entries[next].block)) & mask;
        if (distance >= ((next - place) & mask))
        {
            entries[place] = entries[next];
            place = next;
        }
    }
    entries[place] = {nullptr, 0};
    count--;
    return size;
}

thread_local NativeMemory* NativeMemory::current = nullptr;

NativeMemory::NativeMemory(lua_State* L, lute_NativeMemory host)
    : L(L)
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

void NativeMemory::giveBack(size_t size)
{
    taken -= size;
    host.give_back(L, size);
}

bool NativeMemory::makeRoomForBlock()
{
    size_t size = blocks.bytesOfLargerTable();
    if (size == 0)
        return true;
    // Both tables are there for a moment.
    size_t sizeBefore = blocks.bytesOfTable();
    if (!take(size))
        return false;
    bool hasGrown = blocks.grow();
    giveBack(hasGrown ? sizeBefore : size);
    return hasGrown;
}

void* NativeMemory::allocateOnThread(size_t size)
{
    return current ? current->allocate(size) : malloc(size);
}

void* NativeMemory::allocate(size_t size)
{
    // What `malloc` needs for itself, about.
    constexpr size_t kOverhead = 16;

    if (size > SIZE_MAX - kOverhead || !makeRoomForBlock())
        return nullptr;
    size_t counted = size + kOverhead;
    if (!take(counted))
        return nullptr;
    void* block = malloc(size);
    if (!block)
    {
        giveBack(counted);
        return nullptr;
    }
    // Another thread can have freed what was at this address before.
    removeFromActiveScopes(block);
    blocks.add(block, counted);
    return block;
}

void NativeMemory::removeFromActiveScopes(void* block)
{
    for (NativeMemory* memory = current; memory; memory = memory->outer)
    {
        if (std::optional<size_t> size = memory->blocks.remove(block))
        {
            memory->giveBack(*size);
            return;
        }
    }
}

[[noreturn]] void raiseOutOfMemory(lua_State* L)
{
    luaD_throw(L, LUA_ERRMEM);
}

// These take the place of those of C++. Nothing changes where no `NativeMemory` lives. The throwing `new` and the `delete`
// without a size would do, because the others of the C++ library call them. But Valgrind has its own for that library, also with
// the option in `.gitlab-ci.yml`, and would see memory from one that is given back to the other.

void* operator new(size_t size)
{
    void* block = NativeMemory::allocateOnThread(std::max(size, size_t(1)));
    if (!block)
        throw std::bad_alloc();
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
    if (block)
        NativeMemory::removeFromActiveScopes(block);
    free(block);
}
