// The functions that Rust gives to scripts, from `syntax.cpp`, `compile.cpp`, `resolve.cpp` and `types.cpp`. `check.cpp` compares them with lib.rs.
#pragma once

#include "Luau/Require.h"

#include "lua.h"

#include "native_memory.h"

// As in `lib.rs`, which says what each of them does.
struct lute_ModuleFiles
{
    luarequire_Configuration_init init;
    void* context;
    void (*push_found)(lua_State*, void* context);
    void (*push_file)(lua_State*, void* context, const char* path);
    bool (*is_file)(void* context, const char* path);
    void (*push_input)(lua_State*, void* context);
    int (*prepare_configuration)(lua_State*, void* context);
    bool has_bare_packages;
    bool has_schemes;
};

extern "C"
{

// From `global_requires.cpp`, and only for the host.
const char* find_global_requires(const char* source, size_t size, unsigned char* marks);

int lute_compile(lua_State* L, lute_NativeMemory memory);
const char* lute_configuration_problem(const char* source, size_t size);
int lute_create_span(lua_State* L);
int lute_load(lua_State* L);
int lute_parse(lua_State* L, lute_NativeMemory memory);
int lute_parse_expression(lua_State* L, lute_NativeMemory memory);
int lute_push_require_with_bare_packages(lua_State* L, luarequire_Configuration_init init, void* ctx);
int lute_push_require_with_schemes(lua_State* L, luarequire_Configuration_init init, void* ctx);
int lute_resolve_module(lua_State* L, luarequire_Configuration_init init, void* ctx, bool hasBarePackages, bool hasSchemes);
int lute_type_of_module(lua_State* L, lute_ModuleFiles files, lute_NativeMemory memory, double seconds);

}
