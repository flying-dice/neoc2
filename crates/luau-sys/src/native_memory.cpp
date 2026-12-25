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

size_t Blocks::size() const
{
    return capacity * sizeof(Entry);
}

size_t Blocks::sizeWithOneMore() const
{
    return capacityWithOneMore() * sizeof(Entry);
}

size_t Blocks::capacityWithOneMore() const
{
    constexpr size_t kFirst = 64;

    return (count + 1) * 2 <= capacity ? capacity : std::max(kFirst, capacity * 2);
}

size_t Blocks::placeFor(void* block) const
{
    // Addresses have their differences in the middle. This brings them to the upper half, whose lower end is the place.
    uint64_t mixed = uint64_t(reinterpret_cast<uintptr_t>(block)) * 0x9e3779b97f4a7c15;
    return size_t(mixed >> 32) & (capacity - 1);
}

bool Blocks::resize(size_t newCapacity)
{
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

bool Blocks::add(void* block, size_t size)
{
    size_t wanted = capacityWithOneMore();
    if (wanted != capacity && !resize(wanted))
        return false;
    size_t place = placeFor(block);
    while (entries[place].block)
        place = (place + 1) & (capacity - 1);
    entries[place] = {block, size};
    count++;
    return true;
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
    // What is behind it must not get lost behind a free one, so the next that may be here takes its place.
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

bool NativeMemory::add(void* block, size_t size)
{
    // Another thread can have freed what was at this address before.
    remove(block);
    size_t sizeOfTable = blocks.size();
    size_t more = blocks.sizeWithOneMore() - sizeOfTable;
    if (more > 0 && !take(more))
        return false;
    if (!take(size))
    {
        giveBack(more);
        return false;
    }
    if (!blocks.add(block, size))
    {
        giveBack(more + size);
        return false;
    }
    return true;
}

void NativeMemory::remove(void* block)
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
    // What `malloc` needs for itself, about.
    constexpr size_t kOverhead = 16;

    void* block = malloc(std::max(size, size_t(1)));
    if (!block)
        throw std::bad_alloc();
    if (NativeMemory::current && !NativeMemory::current->add(block, size + kOverhead))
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
    if (block)
        NativeMemory::remove(block);
    free(block);
}
