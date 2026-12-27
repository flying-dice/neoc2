// The functions that Rust gives to scripts, from `syntax.cpp` and `compile.cpp`. `check.cpp` compares them with lib.rs.
#pragma once

#include "lua.h"

#include "native_memory.h"

extern "C"
{

int lute_compile(lua_State* L, lute_NativeMemory memory);
int lute_create_span(lua_State* L);
int lute_load(lua_State* L);
int lute_parse(lua_State* L, lute_NativeMemory memory);
int lute_parse_expression(lua_State* L, lute_NativeMemory memory);

}
