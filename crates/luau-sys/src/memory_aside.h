// What Luau's parser and type checker take outside of the VM, for `syntax.cpp` and `types.cpp`.
#pragma once

#include <algorithm>
#include <cstddef>

#include "lua.h"
#include "lualib.h"

namespace
{

// What Luau makes of a source is not in the memory of the VM. So the VM sets as much aside, and a limit on its memory counts
// for that too. Nothing uses this memory, so most systems only give its addresses. Leaves a value on the stack, which must be
// kept as long as anything made of the source is in use.
void setMemoryAside(lua_State* L, size_t sourceSize, size_t perByte)
{
    // Luau has no larger values.
    constexpr size_t kLargest = size_t(1) << 30;

    lua_rawcheckstack(L, 2);
    lua_createtable(L, 0, 0);
    int count = 0;
    for (size_t left = sourceSize; left > 0;)
    {
        size_t part = std::min(left, kLargest / perByte);
        lua_newuserdata(L, part * perByte);
        lua_rawseti(L, -2, ++count);
        left -= part;
    }
}

} // namespace
