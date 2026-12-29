-- Each call, on the bindings and on the native module.
local calls = {
    function(m) return m.smaller("pear", "apple") end,
    function(m) return m.larger("pear", "apple") end,
    function(m) return m.greeting("Ann") end,
    function(m) return m.greeting("é \0 end") end,
    function(m) return m.first_word("ripe pears") end,
    function(m) return m.head("\xff\0pears", 3) end,
    function(m) return m.reversed("\0\xff") end,
    function(m) return m.double(0.25) end,
    function(m) return m.next_u8(255) end,
    function(m) return m.next_u16(65535) end,
    function(m) return m.next_u32(4294967295) end,
    function(m) return m.next_u64(2 ^ 63) end,
    function(m) return m.next_u64(m.most_seeds()) end,
    function(m) return m.next_usize(7) end,
    function(m) return m.next_i8(127) end,
    function(m) return m.next_i16(-32768) end,
    function(m) return m.next_i32(2147483647) end,
    function(m) return m.next_i64(m.deepest_root()) end,
    function(m) return m.next_isize(-1) end,
    function(m) return m.most_seeds() end,
    function(m) return m.deepest_root() end,
    function(m) return m.is_ripe(101) end,
    function(m) return m.rest() end,
    function(m) return m.variety("boskoop") end,
    function(m) return m.variety("") end,
    function(m) return m.stem("pears") end,
    function(m) return m.stem("fig") end,
    function(m) return m.words(" two  words ") end,
    function(m) return m["end"]() end,
    function(m) return m.count_trees("12") end,
    function(m) return m.count_trees("twelve") end,
    function(m) return m.count_trees("") end,
    function(m) return m.weigh(1.5) end,
    function(m) return m.weigh(0) end,
    function(m) return m.bruise("plum") end,
    function(m) return m.cellar.jars() end,
    function(m) return m.cellar.shelf.label("quince") end,
    function(m) return m.shed.tools() end,
    -- Arguments that the function does not take.
    function(m) return m.greeting(1) end,
    function(m) return m.greeting() end,
    function(m) return m.greeting("\xff") end,
    function(m) return m.double("1") end,
    function(m) return m.next_u8(256) end,
    function(m) return m.next_u8(-1) end,
    function(m) return m.next_i32(0.5) end,
    function(m) return m.next_u64(-1) end,
    function(m) return m.next_i64(true) end,
    function(m) return m.head("pears", nil) end,
}

local function show(value)
    if type(value) ~= "table" then
        return `{typeof(value)} {value}`
    end
    local keys = {}
    for key in value do
        table.insert(keys, key)
    end
    table.sort(keys)
    local parts = {}
    for _, key in keys do
        table.insert(parts, `{key} = {show(value[key])}`)
    end
    return "{" .. table.concat(parts, ", ") .. "}"
end

local function outcome(module, call)
    local results = table.pack(pcall(call, module))
    local shown = {}
    for place = 1, results.n do
        table.insert(shown, show(results[place]))
    end
    local ok, error = results[1], results[2]
    if not ok and type(error) == "table" then
        table.insert(shown, tostring(error))
    end
    return table.concat(shown, "; ")
end

for place, call in calls do
    local expected, got = outcome(bound, call), outcome(native, call)
    assert(got == expected, `call {place}: the bindings give {expected}, the native module {got}`)
end

-- So that the calls above do not only compare two failures.
assert(native.greeting("Ann") == "Hello, Ann!")
assert(tostring(native.most_seeds()) == "18446744073709551615")
assert(select(2, pcall(native.weigh, 0)).code == "rotten")
assert(select(2, pcall(native.count_trees, "twelve")).code == "invalid_digit")

-- What a native module cannot carry is not there, and the bindings have it.
for _, name in { "describe", "halves", "days_left", "joined", "ripen" } do
    assert(bound[name] ~= nil, name)
end
for _, name in { "describe", "halves", "days_left", "joined", "ripen", "Basket" } do
    assert(native[name] == nil, name)
end
