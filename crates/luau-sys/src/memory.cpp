// Luau has no way to give a VM a limit for its memory after it was made, as its own library does for a configuration.

#include <cstddef>
#include <cstdlib>

#include "lua.h"

#include "lstate.h"

// As the allocator of `luaL_newstate`, but no VM gets more than this. An error of Luau follows, as when the system has none left.
static void* allocateWithinLimit(void* vm, void* block, size_t oldSize, size_t newSize)
{
    constexpr size_t MAX_MEMORY = 64 << 20;

    // The last block has the VM itself in it.
    if (newSize == 0)
    {
        free(block);
        return nullptr;
    }
    size_t used = static_cast<global_State*>(vm)->totalbytes;
    if (newSize > oldSize && (newSize > MAX_MEMORY || used > MAX_MEMORY - newSize))
        return nullptr;
    return realloc(block, newSize);
}

extern "C" void luau_limit_memory(lua_State* L)
{
    L->global->frealloc = allocateWithinLimit;
    L->global->ud = L->global;
}
