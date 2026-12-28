#pragma once

#include "Luau/TypeFwd.h"

#include "lua.h"

// Leaves a table with these types on the stack, as Lute's `serializeTypePack`.
void writeTypes(lua_State* L, Luau::TypePackId types);
