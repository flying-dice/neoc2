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
    -- Several results, and both parts of a pair that can be missing.
    function(m) return m.added(1, 2) end,
    function(m) return m.added(4294967295, 2) end,
    function(m) return m.halves("pears") end,
    function(m) return m.halves("é") end,
    function(m) return m.key_and_value("size=12") end,
    function(m) return m.key_and_value("é=") end,
    function(m) return m.key_and_value("pears") end,
    -- Pairs in pairs, which are flat results.
    function(m) return select("#", m.sorted_fruit("ripe pear")), m.sorted_fruit("ripe pear") end,
    function(m) return m.sorted_fruit("") end,
    function(m) return select("#", m.surveyed("plums 3")), m.surveyed("plums 3") end,
    function(m) return m.surveyed("plums -3") end,
    function(m) return m.surveyed("é x") end,
    function(m) return select("#", m.surveyed("plums")), m.surveyed("plums") end,
    function(m) return select("#", m.inventory(5)), m.inventory(5) end,
    function(m) return select("#", m.inventory(0)), m.inventory(0) end,
    function(m) return select("#", m.season_limits()), m.season_limits() end,
    function(m) return select("#", m.measured("3", "4")), m.measured("3", "4") end,
    function(m) return m.measured("3", "four") end,
    function(m) return m.measured("", "4") end,
    function(m) return select("#", m.sorted_fruit_later("ripe é")), m.sorted_fruit_later("ripe é") end,
    -- Whole numbers of 64 bits that can be left out or missing.
    function(m) return m.seconds(2) end,
    function(m) return m.seconds(0) end,
    function(m) return m.doubled_u64() end,
    function(m) return m.doubled_u64(nil) end,
    function(m) return m.doubled_u64(2 ^ 62) end,
    function(m) return m.doubled_u64(m.most_seeds()) end,
    function(m) return m.doubled_u64(-1) end,
    function(m) return m.doubled_i64() end,
    function(m) return m.doubled_i64(-3) end,
    function(m) return m.doubled_i64(m.deepest_root()) end,
    function(m) return m.measure(2.5) end,
    -- Lists of texts, and results that can be missing.
    function(m) return m.joined({ "ripe", "pears" }) end,
    function(m) return m.joined({}) end,
    function(m) return m.joined({ name = "pear" }) end,
    function(m) return m.glued({ "\xff", "\0" }) end,
    function(m) return m.labels() end,
    function(m) return m.labels({ "a", "b" }, { "\xff" }) end,
    function(m) return m.labels({}) end,
    function(m) return m.lines("a\n\xff") end,
    function(m) return m.lines("") end,
    function(m) return m.tail("\xffpears") end,
    function(m) return m.tail("") end,
    function(m) return m.inked("é") end,
    function(m) return m.inked("") end,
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
    -- What is async.
    function(m) return m.ripen(3) end,
    function(m) return m.soaked("pear", "\xff\0") end,
    function(m) return m.pitted("plum stone") end,
    function(m) return m.pitted("é \0") end,
    function(m) return m.blossom("fig") end,
    function(m) return m.blossom("") end,
    function(m) return m.count_later("12") end,
    function(m) return m.count_later("twelve") end,
    function(m) return m.weigh_later(1.5) end,
    function(m) return m.weigh_later(0) end,
    function(m) return m.compost("core") end,
    function(m) return m.spoil("plum") end,
    function(m) return m.halves_later("é") end,
    function(m) return m.key_and_value_later("a=b") end,
    function(m) return m.key_and_value_later("a") end,
    function(m) return m.doubled_u64_later(9223372036854775807) end,
    function(m) return m.doubled_u64_later(nil) end,
    function(m) return m.doubled_i64_later(-3) end,
    function(m) return m.doubled_i64_later() end,
    function(m) return m.doubled_i64_later("three") end,
    function(m) return m.soaked("pear") end,
    function(m) return m.pitted("\xff") end,
    -- Windows has another signature, so one of these is wrong on each system.
    function(m) return m.store(1) end,
    function(m) return m.store("top") end,
    -- Objects, with their methods on them and in the table of their type.
    function(m)
        local basket = m.Basket.new()
        basket:put("pear")
        m.Basket.put(basket, "fig")
        return basket, basket:count(), m.Basket.count(basket), basket:top(), m.Basket.top(basket)
    end,
    function(m)
        local one, other = m.Basket.new(), m.Basket.new()
        one:put("pear")
        other:put("fig")
        one:add_all(other)
        m.Basket.add_all(one, other)
        return one:count(), other:count(), one:top()
    end,
    function(m) return m.packed("plum"):count() end,
    function(m) return m.packed("rotten") end,
    -- Objects among several results: two of their own types, or an error and neither.
    function(m)
        local basket, ripeness = m.crated("pear", 3)
        return select("#", m.crated("fig", 1)), basket, ripeness, basket:count(), basket:top(), ripeness:days()
    end,
    function(m) return m.crated("rotten", 3) end,
    function(m) return m.crated("pear", -1) end,
    -- An object beside a number. The one that the function took is gone.
    function(m)
        local pantry = m.Pantry.new()
        pantry:insert("a", 1)
        local same, count = pantry:counted()
        return select("#", m.Pantry.new():counted()), same, count, same:len(), same:first(), pcall(pantry.len, pantry)
    end,
    -- What `first` copies, `into_first` takes.
    function(m)
        local pantry = m.Pantry.new()
        pantry:insert("b", 2)
        pantry:insert("a", 1)
        local key, value = pantry:first()
        local left = pantry:len()
        local taken, its = pantry:into_first()
        return key, value, left, taken, its, pcall(pantry.len, pantry)
    end,
    function(m) return m.Pantry.new():into_first() end,
    function(m) return m.stamp() end,
    function(m) return m.season(3), m.season(3):name(), m.season(9):name(), m.Season.name(m.season(1)) end,
    -- Two types that give each other.
    function(m)
        local seed = m.Seed.new()
        local tree = seed:sprout()
        return tree, tree:seed(), tree:seed():generation(), tree:seed():sprout():seed():generation(), pcall(seed.generation, seed)
    end,
    -- Rust copies the type, so a function that takes it leaves it to the script.
    function(m)
        local ripeness = m.Ripeness.new(3)
        local days = ripeness:days()
        ripeness:ripen()
        return days, m.Ripeness.days(ripeness), ripeness:days()
    end,
    -- A clone of what the function only lends.
    function(m)
        local tree = m.Seed.new():sprout()
        local ripeness = tree:ripeness()
        ripeness:ripen()
        return ripeness, ripeness:days(), tree:ripeness():days()
    end,
    -- A function that takes an object ends its use.
    function(m)
        local basket = m.Basket.new()
        basket:put("pear")
        local fruits = basket:into_fruits()
        return fruits, pcall(basket.count, basket)
    end,
    function(m)
        local basket = m.Basket.new()
        m.Basket.into_fruits(basket)
        return basket:into_fruits()
    end,
    function(m)
        local basket, other = m.Basket.new(), m.Basket.new()
        m.Basket.into_fruits(other)
        return basket:add_all(other)
    end,
    -- One object twice in a call that changes it.
    function(m)
        local basket = m.Basket.new()
        return basket:add_all(basket)
    end,
    -- Arguments that are no object of the type.
    function(m) return m.Basket.count(m.Seed.new()) end,
    function(m) return m.Basket.count("pear") end,
    function(m) return m.Basket.count() end,
    function(m) return m.Basket.new():add_all(m.stamp()) end,
    function(m) return m.Basket.new():put(1) end,
    function(m) return m.Basket.new().put("pear") end,
    -- Objects that can be missing.
    function(m) return m.pick("plum"), m.pick("plum"):top(), m.pick("rotten") end,
    function(m) return m.windfall(0), m.windfall(3), m.windfall(3):days() end,
    function(m)
        local harvest = m.Harvest.new()
        local none = harvest:ripest()
        harvest:add(3)
        harvest:add(7)
        harvest:add(5)
        local ripest = harvest:ripest()
        ripest:ripen()
        -- A copy, so the harvest keeps what it has.
        return none, ripest, ripest:days(), harvest:ripest():days()
    end,
    -- Loops, over entries that are texts.
    function(m)
        local basket = m.Basket.new()
        for _ in basket do
            error("an empty basket has no entry")
        end
        basket:put("pear")
        basket:put("é \0")
        local fruits, seen = {}, {}
        for fruit in basket do
            table.insert(fruits, fruit)
            -- Reading is fine during a loop, also a second loop.
            for other in basket do
                table.insert(seen, `{fruit} {other} {basket:count()} {basket:top()}`)
            end
        end
        return fruits, seen
    end,
    -- A function that changes the object ends the loop.
    function(m)
        local basket = m.Basket.new()
        basket:put("pear")
        basket:put("fig")
        local first
        for fruit in basket do
            first = fruit
            basket:put("plum")
        end
        return first
    end,
    function(m)
        local basket = m.Basket.new()
        basket:put("pear")
        basket:put("fig")
        local seen = {}
        local ok, error = pcall(function()
            for fruit in basket do
                table.insert(seen, fruit)
                m.Basket.put(basket, "plum")
            end
        end)
        return seen, ok, error, basket:count()
    end,
    -- One that takes it does too.
    function(m)
        local basket = m.Basket.new()
        basket:put("pear")
        for _ in basket do
            basket:into_fruits()
        end
    end,
    -- One that only reads it as another argument does not.
    function(m)
        local basket, other = m.Basket.new(), m.Basket.new()
        basket:put("pear")
        for _ in basket do
            other:add_all(basket)
        end
        return other:count()
    end,
    -- After a loop that stops early, the object can change.
    function(m)
        local basket = m.Basket.new()
        basket:put("pear")
        basket:put("fig")
        for _ in basket do
            break
        end
        basket:put("plum")
        return basket:count()
    end,
    -- Entries that are objects, which Rust makes for the loop. They stay when the loop is over.
    function(m)
        local bed = m.Bed.new(3)
        local sprouts = {}
        for sprout in bed do
            table.insert(sprouts, sprout)
        end
        bed:sow()
        local numbers = {}
        for _, sprout in sprouts do
            table.insert(numbers, sprout:number())
        end
        return sprouts[1], numbers
    end,
    function(m)
        local bed = m.Bed.new(2)
        for _ in bed do
            bed:sow()
        end
    end,
    -- Entries that are copies of what the object has.
    function(m)
        local harvest = m.Harvest.new()
        harvest:add(3)
        harvest:add(7)
        local days = {}
        for ripeness in harvest do
            ripeness:ripen()
            table.insert(days, ripeness:days())
        end
        for ripeness in harvest do
            table.insert(days, ripeness:days())
        end
        return days
    end,
    function(m)
        local harvest = m.Harvest.new()
        harvest:add(3)
        for _ in harvest do
            harvest:add(4)
        end
    end,
    -- Any value of a script, which a function only takes.
    function(m) return m.weed(1), m.weed("\xff"), m.weed(true), m.weed(nil), m.weed({}), m.weed(print), m.weed(m.most_seeds()) end,
    function(m) return m.preserve({ "pear" }), m.bury("pear", 1), m.bury(nil, 4294967295) end,
    function(m) return m.weed() end,
    function(m) return m.preserve() end,
    function(m) return m.bury() end,
    -- An object is gone then, and is dropped, unless the function never drops it.
    function(m)
        local before = m.Stone.dropped()
        local stone = m.Stone.new()
        m.weed(stone)
        local dropped = m.Stone.dropped() - before
        local _, again = pcall(m.weed, stone)
        return dropped, string.gsub(again, "^.-:%d+: ", "")
    end,
    function(m)
        local before = m.Stone.dropped()
        local stone = m.Stone.new()
        m.preserve(stone)
        local dropped = m.Stone.dropped() - before
        local _, again = pcall(m.bury, stone, 1)
        return dropped, string.gsub(again, "^.-:%d+: ", "")
    end,
    function(m)
        local before = m.Stone.dropped()
        local depth = m.bury(m.Stone.new(), 2)
        return depth, m.Stone.dropped() - before
    end,
    -- A wrong argument beside it leaves the object to the script.
    function(m)
        local before = m.Stone.dropped()
        local stone = m.Stone.new()
        local refused = pcall(m.bury, stone, -1)
        local kept = m.Stone.dropped() - before
        m.weed(stone)
        return refused, kept, m.Stone.dropped() - before
    end,
    -- It ends a loop over the object, as a function that takes it does.
    function(m)
        local basket = m.Basket.new()
        basket:put("pear")
        basket:put("fig")
        for _ in basket do
            m.weed(basket)
        end
    end,
}

local function show(value)
    -- An object shows as its address, which differs. A 64-bit integer shows as its digits.
    if type(value) == "userdata" and typeof(value) ~= "u64" and typeof(value) ~= "i64" then
        return typeof(value)
    end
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
local function filled(module)
    local basket = module.Basket.new()
    basket:put("pear")
    basket:put("fig")
    return basket
end

local of_some = {
    { function(m) return m.drive_of("c:pears") end, "drive_of: scripts only get it on windows" },
    { function(m) return m.graft("pear") end, "graft: scripts only get it on linux and macos" },
    { function(m) return m.pond.frogs() end, "frogs: scripts only get it on linux" },
    -- Methods of an object, on it and in the table of its type.
    { function(m) return filled(m):shake() end, "shake: scripts only get it on linux and macos" },
    { function(m) return m.Basket.shake(filled(m)) end, "shake: scripts only get it on linux and macos" },
    { function(m) return filled(m):lid() end, "lid: scripts only get it on windows" },
    { function(m) return m.Basket.lid(filled(m)) end, "lid: scripts only get it on windows" },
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

local basket = native.Basket.new()
basket:put("pear")
assert(typeof(basket) == "Basket" and basket:count() == 1)
assert(string.find(select(2, pcall(basket.add_all, basket, basket)), "this call uses the Basket already", 1, true))
assert(table.concat(basket:into_fruits()) == "pear")
assert(string.find(select(2, pcall(basket.count, basket)), "the Basket is gone, 'into_fruits' took it", 1, true))
assert(select(2, pcall(native.packed, "rotten")).code == "rotten")
assert(native.Ripeness.new(3):days() == 3 and native.Seed.new():sprout():seed():generation() == 1)

-- An object of the bindings is no object to the library, and the other way round.
local ours, theirs = bound.Basket.new(), native.Basket.new()
local refused = "invalid argument #1 to 'count' (this Basket is of another module, which has a type of its own"
for _, call in { { native.Basket.count, ours }, { bound.Basket.count, theirs } } do
    local ok, error = pcall(call[1], call[2])
    assert(not ok and string.find(error, refused, 1, true), error)
end

-- A function that takes any value takes an object of the other module too, and its own library frees it.
for _, case in { { native.weed, bound, 1 }, { bound.weed, native, 1 }, { native.preserve, bound, 0 }, { bound.preserve, native, 0 } } do
    local take, of, expected = case[1], case[2], case[3]
    local before_bound, before_native = bound.Stone.dropped(), native.Stone.dropped()
    local stone = of.Stone.new()
    take(stone)
    local of_bound, of_native = bound.Stone.dropped() - before_bound, native.Stone.dropped() - before_native
    local own, other = of_bound, of_native
    if of == native then
        own, other = of_native, of_bound
    end
    assert(own == expected and other == 0, `{own} and {other} stones were dropped`)
    assert(not pcall(take, stone))
end

-- An object of the library has its methods only.
assert(ours.new ~= nil and theirs.new == nil)

-- So that the loops above do not only compare two failures.
theirs:put("pear")
theirs:put("fig")
local seen = {}
for fruit in theirs do
    table.insert(seen, fruit)
end
assert(table.concat(seen, " ") == "pear fig")
local ended, why = pcall(function()
    for _ in theirs do
        theirs:put("plum")
    end
end)
assert(not ended and string.find(why, "'put' ended this loop, because it can change the Basket", 1, true), why)
assert(native.pick("plum"):count() == 1 and native.pick("rotten") == nil and native.windfall(2):days() == 2)

-- A loop with two values for each entry.
local tags, their_tags = bound.Tags.new(), native.Tags.new()
tags:add("ripe")
their_tags:add("ripe")
local function entries(of)
    local found = {}
    for one, other in of do
        table.insert(found, `{show(one)}, {show(other)}`)
    end
    return table.concat(found, "; ")
end
assert(entries(tags) == "string ripe, number 4" and entries(their_tags) == entries(tags))

-- A map of what a script chooses. Each step goes on with the map of its module, and both give the same.
local function large(module, number)
    return module.next_u64(number - 1)
end
local function signed(module, number)
    return module.next_i64(number - 1)
end
local steps = {
    function(p) return p:is_empty(), p:len(), p:first() end,
    function(p) return p:pop_first() end,
    function(p) return entries(p) end,
    function(p) return p:insert("b", 1), p:insert("a", "\xff"), p:insert("", 0 / 0), p:insert("a\0", false) end,
    function(p) return p:insert(2.5, 1), p:insert(true, 2), p:insert(false, 3), p:insert(-0, -0) end,
    -- A number and a 64-bit integer with its value are one key.
    function(p, m) return p:insert(5, "five"), p:insert(large(m, 5), "u64"), p:get(signed(m, 5)), p:get(5) end,
    function(p, m) return p:insert(large(m, 9007199254740993), "large"), p:get(9007199254740993), p:get(large(m, 9007199254740993)) end,
    function(p, m) return p:insert(signed(m, -3), m.most_seeds()), p:get(-3), p:get(0) end,
    function(p) return p:len(), p:first() end,
    function(p) return entries(p) end,
    function(p) return p:get("b"), p:get("none"), p:get("\xff") end,
    function(p, m) return p:has_value("u64"), p:has_value(0 / 0), p:has_value(1), p:has_value(large(m, 1)), p:has_value("1") end,
    function(p) return p:claim("new", 1) end,
    function(p) return p:claim("new", 2) end,
    function(p) return p:get("new") end,
    function(p) return p:remove("new"), p:remove("new"), p:remove(2.5) end,
    function(p) return p:pop_first() end,
    function(p) return p:pop_first() end,
    function(p) return p:insert(0 / 0, 1) end,
    function(p) return p:claim(0 / 0, 1) end,
    function(p) return p:get(0 / 0) end,
    function(p) return p:remove(0 / 0) end,
    function(p) return p:insert({}, 1) end,
    function(p) return p:insert(1, print) end,
    function(p) return p:insert(1) end,
    function(p) return p:get() end,
    function(p) return p:has_value() end,
    function(p) return entries(p) end,
    -- A loop that stops early leaves the map as it is, and reading is fine during one.
    function(p)
        for key in p do
            break
        end
        local found = {}
        for key, value in p do
            table.insert(found, show(p:get(key)))
        end
        return table.concat(found, " "), p:insert("after", 1)
    end,
    function(p)
        for key, value in p do
            p:insert("during", value)
        end
    end,
    function(p) return entries(p) end,
}
local ours_map, theirs_map = bound.Pantry.new(), native.Pantry.new()
local outcomes = {}
for place, step in steps do
    local expected = outcome(bound, function(m) return step(ours_map, m) end)
    local got = outcome(native, function(m) return step(theirs_map, m) end)
    assert(got == expected, `step {place}: the bindings give {expected}, the native module {got}`)
    outcomes[place] = got
end
-- So that the steps do not only compare two failures.
local function said(place, words)
    assert(string.find(outcomes[place], words, 1, true), `step {place}: {outcomes[place]}`)
end
said(6, "string five; string u64")
said(14, "there is something under this key already")
said(19, "NaN cannot be compared")
said(29, "string u64")
said(30, "'insert' ended this loop, because it can change the Pantry")

-- What a native module cannot carry is not there, and the bindings have it.
for _, name in { "gather", "pruned", "worm" } do
    assert(bound[name] ~= nil, name)
    assert(native[name] == nil, name)
end
assert(bound.Pantry.set ~= nil and native.Pantry.set == nil)
assert(native.Stock.empty():size() == 0 and bound.Stock.empty():size() == 0)

-- What stays on the thread of the script only the bindings have, and there it sees what that thread has done.
bound.prune(3)
native.prune(3)
assert(bound.pruned() == 3)
