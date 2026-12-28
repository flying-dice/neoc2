// Lute's `type.cpp`, but with a limit for what a short source can make it write.
//
// It writes a type once for each way that leads to it. Eight types that contain each other have millions of ways, and Lute 1.0.0 takes over 10 GB for them. This does as Lute up to `kMostCopies` types and tables in them. After that, a type that has been written already is the same table wherever it is.

// All that `type.cpp` includes. So the `final` that goes away is only the one of its struct.
#include "lute/common.h"
#include "lute/type.h"

#include "Luau/ToString.h"
#include "Luau/Type.h"
#include "Luau/TypeFwd.h"
#include "Luau/VisitType.h"

#include "lua.h"
#include "lualib.h"

#define final
#include "type.cpp"
#undef final

#include "serialize.h"

namespace
{

using namespace Luau;

// They take about 0.1 GB. The largest module of Lute's own library needs 382.
constexpr size_t kMostCopies = 500'000;

struct SharingSerialize : TypeSerialize
{
    using TypeSerialize::TypeSerialize;

    template<typename Id, typename Type>
    bool write(Id id, const Type& type)
    {
        if (pushWritten(id))
            return false;
        copies += tablesIn(type);
        return TypeSerialize::visit(id, type);
    }

    // clang-format off
    bool visit(TypeId id, const PrimitiveType& type) override { return write(id, type); }
    bool visit(TypeId id, const AnyType& type) override { return write(id, type); }
    bool visit(TypeId id, const UnknownType& type) override { return write(id, type); }
    bool visit(TypeId id, const NeverType& type) override { return write(id, type); }
    bool visit(TypeId id, const SingletonType& type) override { return write(id, type); }
    bool visit(TypeId id, const NegationType& type) override { return write(id, type); }
    bool visit(TypeId id, const UnionType& type) override { return write(id, type); }
    bool visit(TypeId id, const IntersectionType& type) override { return write(id, type); }
    bool visit(TypeId id, const GenericType& type) override { return write(id, type); }
    bool visit(TypeId id, const FunctionType& type) override { return write(id, type); }
    bool visit(TypeId id, const TableType& type) override { return write(id, type); }
    bool visit(TypeId id, const ExternType& type) override { return write(id, type); }
    bool visit(TypePackId id, const TypePack& type) override { return write(id, type); }
    bool visit(TypePackId id, const VariadicTypePack& type) override { return write(id, type); }
    bool visit(TypePackId id, const GenericTypePack& type) override { return write(id, type); }
    // clang-format on

    // Lute writes the table of such a type, and then adds the metatable to it. So that table must be one of its own.
    bool visit(TypeId id, const MetatableType& type) override
    {
        if (pushWritten(id))
            return false;
        TypeId table = follow(type.table);
        checkStack(L, 3);
        // While that table is being written, Lute adds the metatable to it.
        if (copies > kMostCopies && !seen.count(const_cast<void*>(static_cast<const void*>(table))))
        {
            traverse(table);
            // This has the same tables in it.
            lua_clonetable(L, -1);
            lua_remove(L, -2);
            registerType(id);
            traverse(type.metatable);
            lua_setfield(L, -2, "metatable");
            return false;
        }
        pushEntry(table);
        int before = lua_gettop(L);
        ownTable = table;
        TypeSerialize::visit(id, type);
        ownTable = nullptr;

        // What this table is elsewhere, where it has no metatable.
        lua_pushlightuserdata(L, const_cast<void*>(static_cast<const void*>(table)));
        lua_pushvalue(L, before);
        lua_rawset(L, refsTableIndex);
        lua_remove(L, before);
        return false;
    }

private:
    // What a type has in it by itself. Each property is a table, and everything else has a place in one.
    template<typename Type>
    static size_t tablesIn(const Type&)
    {
        return 0;
    }
    static size_t tablesIn(const TableType& type)
    {
        return type.props.size();
    }
    static size_t tablesIn(const ExternType& type)
    {
        return type.props.size();
    }
    static size_t tablesIn(const UnionType& type)
    {
        return type.options.size();
    }
    static size_t tablesIn(const IntersectionType& type)
    {
        return type.parts.size();
    }
    static size_t tablesIn(const FunctionType& type)
    {
        return type.argNames.size() + type.generics.size() + type.genericPacks.size();
    }
    static size_t tablesIn(const TypePack& type)
    {
        return type.head.size();
    }

    void pushEntry(const void* id)
    {
        lua_pushlightuserdata(L, const_cast<void*>(id));
        lua_rawget(L, refsTableIndex);
    }

    // Whether there have been too many copies, and this one is there.
    bool pushWritten(const void* id)
    {
        if (id == ownTable)
        {
            ownTable = nullptr;
            return false;
        }
        if (++copies <= kMostCopies)
            return false;
        checkStack(L, 1);
        pushEntry(id);
        if (!lua_isnil(L, -1))
            return true;
        lua_pop(L, 1);
        return false;
    }

    size_t copies = 0;
    const void* ownTable = nullptr;
};

} // namespace

void writeTypes(lua_State* L, Luau::TypePackId types)
{
    SharingSerialize serializer(L);
    serializer.traverse(types);
    lua_setreadonly(L, -1, 1);
}
