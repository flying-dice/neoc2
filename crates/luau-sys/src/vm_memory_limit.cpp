// Luau's library makes the VM of a configuration itself, without a limit for its memory. Luau has nothing to set one afterwards.

#include <cstddef>
#include <cstdlib>

#include "lua.h"

#include "lstate.h"

// As the allocator of `luaL_newstate`, but the VM gets no more than its limit. An error of Luau follows, as when the system has
// none left.
static void* allocateWithinLimit(void* vm, void* block, size_t oldSize, size_t newSize)
{
    // The last block has the VM itself in it.
    if (newSize == 0)
    {
        free(block);
        return nullptr;
    }
    auto state = static_cast<global_State*>(vm);
    size_t limit = reinterpret_cast<size_t>(state->cb.userdata);
    if (newSize > oldSize && (state->totalbytes > limit || newSize - oldSize > limit - state->totalbytes))
        return nullptr;
    return realloc(block, newSize);
}

extern "C" void limit_vm_memory(lua_State* L, size_t limit)
{
    // This is for the host, and Luau's library puts nothing there.
    lua_callbacks(L)->userdata = reinterpret_cast<void*>(limit);
    L->global->frealloc = allocateWithinLimit;
    L->global->ud = L->global;
}
