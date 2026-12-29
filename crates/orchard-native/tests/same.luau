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
    -- Overloads.
    function(m) return m.describe(1.5) end,
    function(m) return m.describe("pear") end,
    function(m) return m.same(2.5) end,
    function(m) return m.same("é \0") end,
    function(m) return m.plant(12) end,
    function(m) return m.plant("12") end,
    function(m) return m.plant(-1) end,
    function(m) return m.plant("twelve") end,
    function(m) return m.priced(3) end,
    function(m) return m.priced("three", "crate") end,
    function(m) return m.priced(3, nil) end,
    function(m) return m.priced(3, "box", "more") end,
    -- What can be left out.
    function(m) return m.days_left(1) end,
    function(m) return m.days_left(101) end,
    function(m) return m.digits("ff", 16) end,
    function(m) return m.digits("12") end,
    function(m) return m.digits("") end,
    function(m) return m.digits("x", nil) end,
    function(m) return m.sorted_by() end,
    function(m) return m.sorted_by(1.5, false, "é", "\xff\0") end,
    function(m) return m.sorted_by(nil, nil, "name") end,
    function(m) return m.small() end,
    function(m) return m.small(255, 65535, -128, -32768) end,
    function(m) return m.lower() end,
    function(m) return m.lower(-2147483648) end,
    function(m) return m.further() end,
    function(m) return m.further(7) end,
    function(m) return m.further(2 ^ 53 - 1) end,
    function(m) return m.back(-7) end,
    function(m) return m.back(nil) end,
    -- Lists of texts, and results that can be missing.
    function(m) return m.joined({ "ripe", "pears" }) end,
    function(m) return m.joined({}) end,
    function(m) return m.joined({ name = "pear" }) end,
    function(m) return m.packed({ "\xff", "\0" }) end,
    function(m) return m.labels() end,
    function(m) return m.labels({ "a", "b" }, { "\xff" }) end,
    function(m) return m.labels({}) end,
    function(m) return m.lines("a\n\xff") end,
    function(m) return m.lines("") end,
    function(m) return m.tail("\xffpears") end,
    function(m) return m.tail("") end,
    function(m) return m.stamp("é") end,
    function(m) return m.stamp("") end,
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
    -- Windows has another signature, so one of these is wrong on each system.
    function(m) return m.store(1) end,
    function(m) return m.store("top") end,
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

-- What only some systems have. Where the bindings have it, both give the same. Elsewhere, a call of the native module says where
-- it is.
local of_some = {
    { function(m) return m.drive_of("c:pears") end, "drive_of: scripts only get it on windows" },
    { function(m) return m.graft("pear") end, "graft: scripts only get it on linux and macos" },
    { function(m) return m.pond.frogs() end, "frogs: scripts only get it on linux" },
}

local absent = 0
for place, case in of_some do
    local call, words = case[1], case[2]
    if pcall(call, bound) then
        local expected, got = outcome(bound, call), outcome(native, call)
        assert(got == expected, `of some {place}: the bindings give {expected}, the native module {got}`)
    else
        absent += 1
        local ok, error = pcall(function()
            return call(native)
        end)
        local message = string.gsub(tostring(error), "^.-:%d+: ", "")
        assert(not ok and message == words, `of some {place}: {message}, not {words}`)
    end
end
-- Each system lacks at least one of them.
assert(absent > 0)

-- A wrong argument that the library reads itself has another wording: the call, the error of the bindings, and that of the native
-- module, each without the place in the script.
local wrong = {
    {
        function(m) return m.describe(true) end,
        "invalid argument #1 to 'describe' (number expected, got boolean)",
        "describe: invalid argument #1 (number expected, got boolean)",
    },
    {
        function(m) return m.same() end,
        "missing argument #1 to 'same' (number expected)",
        "same: invalid argument #1 (number expected, got nil)",
    },
    {
        function(m) return m.plant({}) end,
        "invalid argument #1 to 'plant' (number expected, got table)",
        "plant: invalid argument #1 (number expected, got table)",
    },
    {
        function(m) return m.priced("\xff") end,
        "invalid argument #1 to 'priced' (UTF-8 text expected)",
        "priced: invalid argument #1 (UTF-8 text expected)",
    },
    {
        function(m) return m.priced(1, true) end,
        "invalid argument #2 to 'priced' (string expected, got boolean)",
        "priced: invalid argument #2 (string expected, got boolean)",
    },
    {
        function(m) return m.small(256) end,
        "invalid argument #1 to 'small' (whole number from 0 to 255 expected)",
        "small: invalid argument #1 (whole number from 0 to 255 expected)",
    },
    {
        function(m) return m.small(nil, 0.5) end,
        "invalid argument #2 to 'small' (whole number from 0 to 65535 expected)",
        "small: invalid argument #2 (whole number from 0 to 65535 expected)",
    },
    {
        function(m) return m.lower(0 / 0) end,
        "invalid argument #1 to 'lower' (whole number from -2147483648 to 2147483647 expected)",
        "lower: invalid argument #1 (whole number from -2147483648 to 2147483647 expected)",
    },
    {
        function(m) return m.further(-1) end,
        "invalid argument #1 to 'further' (whole number from 0 to 9007199254740992 expected)",
        "further: invalid argument #1 (whole number from 0 to 9007199254740992 expected)",
    },
    {
        function(m) return m.further(2 ^ 53) end,
        "result of 'further' is beyond 2^53: 9007199254740993",
        "further: result is beyond 2^53: 9007199254740993",
    },
    {
        function(m) return m.sorted_by(true) end,
        "invalid argument #1 to 'sorted_by' (number expected, got boolean)",
        "sorted_by: invalid argument #1 (number expected, got boolean)",
    },
    {
        function(m) return m.sorted_by(nil, 1) end,
        "invalid argument #2 to 'sorted_by' (boolean expected, got number)",
        "sorted_by: invalid argument #2 (boolean expected, got number)",
    },
    {
        function(m) return m.joined("pears") end,
        "invalid argument #1 to 'joined' (table expected, got string)",
        "joined: invalid argument #1 (table expected, got string)",
    },
    {
        function(m) return m.joined({ "a", 2 }) end,
        "invalid argument #1 to 'joined' (string expected at 2, got number)",
        "joined: invalid argument #1 (string expected at 2, got number)",
    },
    {
        function(m) return m.joined({ "\xff" }) end,
        "invalid argument #1 to 'joined' (UTF-8 text expected at 1)",
        "joined: invalid argument #1 (UTF-8 text expected at 1)",
    },
    {
        function(m) return m.labels(nil, { true }) end,
        "invalid argument #2 to 'labels' (string expected at 1, got boolean)",
        "labels: invalid argument #2 (string expected at 1, got boolean)",
    },
}

for place, case in wrong do
    local call, of_bound, of_native = case[1], case[2], case[3]
    for module, expected in { [bound] = of_bound, [native] = of_native } do
        local ok, error = pcall(call, module)
        local message = string.gsub(tostring(error), "^.-:%d+: ", "")
        assert(not ok and message == expected, `wrong {place}: {message}, not {expected}`)
    end
end

-- So that the calls above do not only compare two failures.
assert(native.greeting("Ann") == "Hello, Ann!")
assert(native.describe(1.5) == "1.5" and native.same(2.5) == 2.5 and native.plant("12") == 12)
assert(native.priced(3) == "3 each" and native.digits("ff", 16) == 255 and native.days_left(1) == 99)
assert(native.joined({ "ripe", "pears" }) == "ripe pears" and native.labels({ "a" })[1] == "a 0")
assert(select(2, pcall(native.plant, "twelve")).code == "invalid_digit")
assert(tostring(native.most_seeds()) == "18446744073709551615")
assert(select(2, pcall(native.weigh, 0)).code == "rotten")
assert(select(2, pcall(native.count_trees, "twelve")).code == "invalid_digit")

-- What a native module cannot carry is not there, and the bindings have it.
for _, name in { "halves", "seconds", "ripen" } do
    assert(bound[name] ~= nil, name)
end
for _, name in { "halves", "seconds", "ripen", "Basket" } do
    assert(native[name] == nil, name)
end
