// The functions that Rust gives to scripts, from `syntax.cpp`, `compile.cpp` and `types.cpp`. `check.cpp` compares them with lib.rs.
#pragma once

#include "lua.h"

#include "native_memory.h"

// As in `lib.rs`, which says what each of them does.
struct lute_ModuleFiles
{
    lua_CFunction read;
    lua_CFunction resolve;
    lua_CFunction configurations;
    int (*prepare_configuration)(lua_State*);
};

extern "C"
{

int lute_compile(lua_State* L, lute_NativeMemory memory);
int lute_create_span(lua_State* L);
int lute_load(lua_State* L);
int lute_parse(lua_State* L, lute_NativeMemory memory);
int lute_parse_expression(lua_State* L, lute_NativeMemory memory);
int lute_type_of_module(lua_State* L, lute_ModuleFiles functions, lute_NativeMemory memory);

}
