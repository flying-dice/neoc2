#include "luacode.h"

// With the options here, so that Rust need not know the layout of `lua_CompileOptions`.
extern "C" char* compile_for_speed(const char* source, size_t size, size_t* bytecode_size)
{
    lua_CompileOptions options = {};
    options.optimizationLevel = 2; // also inlines functions and unrolls loops
    options.debugLevel = 1;        // lines and names of functions, as by default
    return luau_compile(source, size, &options, bytecode_size);
}
