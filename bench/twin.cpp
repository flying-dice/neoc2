// What `crates/luau-vm/src/vm.rs` and `bench/src/main.rs` do, in the same order, on Luau's own API.
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string>
#include "lua.h"
#include "luacode.h"
#include "luacodegen.h"
#include "lualib.h"

static void fail(const char* message) { fprintf(stderr, "twin: %s\n", message), exit(1); }

template<class F> static int trampoline(lua_State* L) {
    (*static_cast<F*>(lua_touserdata(L, 1)))(L);
    return 0;
}
template<class F> static void protect(lua_State* L, F body) {
    if (lua_cpcall(L, trampoline<F>, &body) != LUA_OK) fail(lua_tostring(L, -1));
}

// Luau's, but each line in one piece.
static int print(lua_State* L) {
    std::string line;
    for (int i = 1, n = lua_gettop(L); i <= n; i++) {
        size_t size;
        const char* text = luaL_tolstring(L, i, &size);
        if (i > 1) line += '\t';
        line.append(text, size);
        lua_pop(L, 1);
    }
    line += '\n';
    fwrite(line.data(), 1, line.size(), stdout);
    return 0;
}

static lua_State* open_vm() {
    lua_State* L = luaL_newstate();
    if (!L) fail("not enough memory");
    protect(L, [](lua_State* L) {
        luaL_openlibs(L);
        lua_pushstring(L, "print");
        lua_pushcclosurek(L, print, "print", 1, nullptr);
        lua_setfield(L, LUA_GLOBALSINDEX, "print");
        luaL_sandbox(L);
    });
    protect(L, [](lua_State* L) {
        if (luau_codegen_supported()) luau_codegen_create(L);
    });
    return L;
}

static void add_function(lua_State* L, const char* name, lua_CFunction function) {
    protect(L, [=](lua_State* L) {
        lua_setreadonly(L, LUA_GLOBALSINDEX, 0);
        lua_pushstring(L, name);
        lua_pushcclosurek(L, function, name, 1, nullptr);
        lua_setfield(L, LUA_GLOBALSINDEX, name);
    });
    lua_setreadonly(L, LUA_GLOBALSINDEX, 1);
}

static int one(lua_State* L) { lua_pushnumber(L, 1.0); return 1; }
static int add(lua_State* L) {
    double a = luaL_checknumber(L, 1);
    double b = luaL_checknumber(L, 2);
    lua_pushnumber(L, a + b);
    return 1;
}
static int add_positive(lua_State* L) {
    double a = luaL_checknumber(L, 1);
    double b = luaL_checknumber(L, 2);
    if (!(a >= 0.0)) luaL_error(L, "negative");
    lua_pushnumber(L, a + b);
    return 1;
}
static const int U64_TAG = 1;
static uint64_t mix(uint64_t bits) { return bits ^ (bits >> 32); }
static uint64_t check_u64(lua_State* L, int argument) {
    if (lua_lightuserdatatag(L, argument) == U64_TAG) return mix(uintptr_t(lua_tolightuserdata(L, argument)));
    double number = luaL_checknumber(L, argument);
    if (!(number >= 0.0 && number < 0x1p64 && number == double(uint64_t(number)))) luaL_error(L, "no u64");
    return uint64_t(number);
}
static int next_u64(lua_State* L) {
    uint64_t next = check_u64(L, 1) + 1;
    lua_pushlightuserdatatagged(L, reinterpret_cast<void*>(uintptr_t(mix(next))), U64_TAG);
    return 1;
}
static int show_u64(lua_State* L) { lua_pushfstring(L, "%s", std::to_string(check_u64(L, 1)).c_str()); return 1; }
// Only what the script needs. No case counts it.
static void add_u64_type(lua_State* L) {
    protect(L, [](lua_State* L) {
        lua_pushlightuserdatatagged(L, nullptr, U64_TAG);
        lua_createtable(L, 0, 1);
        lua_pushcfunction(L, show_u64, "__tostring");
        lua_setfield(L, -2, "__tostring");
        lua_setmetatable(L, -2);
    });
}

static const int OBJECT_TAG = 1;
struct Counter {
    const void* type;
    int uses; // -1 while a function changes it
    bool is_gone;
    double count;
};
static const char COUNTER_TYPE = 0;
static int counter(lua_State* L) {
    *static_cast<Counter*>(lua_newuserdatatagged(L, sizeof(Counter), OBJECT_TAG)) = {&COUNTER_TYPE, 0, false, 0.0};
    return 1;
}
static int count(lua_State* L) {
    Counter* counter = static_cast<Counter*>(lua_touserdatatagged(L, 1, OBJECT_TAG));
    if (!counter || counter->type != &COUNTER_TYPE) luaL_typeerrorL(L, 1, "Counter");
    if (counter->uses != 0 || counter->is_gone) luaL_error(L, "in use or gone");
    double by = luaL_checknumber(L, 2); // It can raise, so it comes before the mark.
    counter->uses = -1;
    counter->count += by;
    lua_pushnumber(L, counter->count);
    counter->uses = 0;
    return 1;
}

static int size(lua_State* L) {
    size_t length = 0;
    luaL_checklstring(L, 1, &length);
    lua_pushnumber(L, double(length));
    return 1;
}

// `Vm::run`: keep it in step with vm.rs. Nothing else here depends on how a script runs.
static void run(lua_State* L, const char* name, const char* source, size_t length) {
    protect(L, [=](lua_State* main) {
        lua_State* script = lua_newthread(main);
        protect(script, [=](lua_State* L) {
            luaL_sandboxthread(L);
            size_t code_size = 0;
            char* code = luau_compile(source, length, nullptr, &code_size);
            if (!code) fail("not enough memory");
            bool loaded = luau_load(L, name, code, code_size, 0) == LUA_OK;
            if (loaded) luau_codegen_compile(L, -1);
            if (!loaded || lua_pcall(L, 0, 0, 0) != LUA_OK) {
                luaL_tolstring(L, -1, nullptr);
                lua_error(L);
            }
            free(code);
        });
    });
}

extern "C" void twin_script(const char* source, size_t length) {
    lua_State* L = open_vm();
    add_function(L, "one", one);
    add_function(L, "add", add);
    add_function(L, "size", size);
    add_function(L, "typed", add_positive);
    add_u64_type(L);
    add_function(L, "next_u64", next_u64);
    add_function(L, "counter", counter);
    add_function(L, "count", count);
    run(L, "=bench", source, length);
    lua_close(L);
}

extern "C" void twin_start(uint64_t times) {
    for (uint64_t i = 0; i < times; i++) lua_close(open_vm());
}
