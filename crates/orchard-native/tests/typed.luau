--!strict
-- Luau's checker takes this with `native.luau`, and it runs with the library, so the types say what the library does.
local orchard = require("./orchard/native")

local basket: orchard.Basket = orchard.Basket.new()
basket:put("pear")
orchard.Basket.put(basket, "fig")
basket:add_all(orchard.packed("plum"))
assert(basket:count() == 3 and orchard.Basket.count(basket) == 3)
assert(basket:top() == "plum")
local fruits: {string} = basket:into_fruits()
assert(#fruits == 3)
assert(not pcall(orchard.Basket.count, basket))

local seed: orchard.Seed = orchard.Seed.new()
local tree: orchard.Tree = seed:sprout()
assert(tree:seed():generation() == 1)
local ripeness: orchard.Ripeness = tree:ripeness()
ripeness:ripen()
assert(ripeness:days() == 1 and tree:ripeness():days() == 0)

assert(orchard.Season.name(orchard.season(3)) == "spring" and orchard.season(9):name() == "autumn")
local stamp: orchard.Stamp = orchard.stamp()
assert(typeof(stamp) == "Stamp")

-- The checker knows what a loop gives, and that an object can be missing.
local bed: orchard.Bed = orchard.Bed.new(2)
for sprout in bed do
    local typed: orchard.Sprout = sprout
    local number: number = typed:number()
    assert(number < 2)
end
local full: orchard.Basket = orchard.Basket.new()
full:put("pear")
for fruit in full do
    local name: string = fruit
    assert(name == "pear")
end
local harvest: orchard.Harvest = orchard.Harvest.new()
harvest:add(3)
for one in harvest do
    local days: number = one:days()
    assert(days == 3)
end
local ripest: orchard.Ripeness? = harvest:ripest()
assert(ripest and ripest:days() == 3)
local picked: orchard.Basket? = orchard.pick("plum")
assert(picked and picked:count() == 1)
local windfall: orchard.Windfall? = orchard.windfall(0)
assert(windfall == nil)

-- Any value, also an object, which is gone then.
local stone: orchard.Stone = orchard.Stone.new()
orchard.weed(stone)
orchard.weed(1)
orchard.preserve({ "pear" })
local depth: number = orchard.bury("pear", 2)
assert(depth == 3 and orchard.Stone.dropped() == 1)

-- What is async is declared as any function.
local juice: string = orchard.soaked("pear", "juice")
local pitted: string = orchard.pitted("plum stone")
local blossom: string? = orchard.blossom("")
local later: number = orchard.count_later("3")
local first: string, second: string = orchard.halves_later("pear")
local key: string?, value: string? = orchard.key_and_value_later("none")
-- Pairs in pairs are flat results for the checker too.
local whole: string, loud: string, is_empty: boolean, words: {string} = orchard.sorted_fruit("ripe pear")
assert(whole == "ripe pear" and loud == "RIPE PEAR" and not is_empty and #words == 2)
local row: string?, trees, count, bytes: string? = orchard.surveyed("plums 3")
assert(row == "plums" and tostring(trees) == "3" and tostring(count) == "3" and bytes == "plums 3")
local crates: number, unit: string, half: number, is_full: boolean, raw: string, names: {string}, known, least =
    orchard.inventory(5)
assert(crates == 5 and unit == "crates" and half == 2.5 and is_full and raw == "\0\xff")
assert(names[1] == "pear" and tostring(known) == "5" and typeof(least) == "i64")
local months: number, has_end: boolean, of: string = orchard.season_limits()
assert(months == 12 and has_end and of == "months")
orchard.compost("core")
assert(first == "pe" and second == "ar" and key == nil and value == nil)
assert(juice == "pearjuice" and pitted == "plum" and blossom == nil and later == 3)
assert(orchard.ripening.wait(1) == "ripe")

-- The checker knows what is in a map.
local pantry: orchard.Pantry<string, number> = orchard.Pantry.new()
assert(pantry:insert("pears", 3) == nil)
local count: number? = pantry:get("pears")
assert(count == 3)
for name, number in pantry do
    local text: string = name
    local of: number = number
    assert(text == "pears" and of == 3)
end
local first: string?, its: number? = pantry:first()
assert(first == "pears" and its == 3)

-- Also for objects among several results.
local basket: orchard.Basket, ripeness: orchard.Ripeness = orchard.crated("pear", 3)
assert(basket:top() == "pear" and ripeness:days() == 3)
local same: orchard.Pantry<string, number>, size: number = pantry:counted()
assert(same:len() == 1 and size == 1)
local taken: string?, its_value: number? = same:into_first()
assert(taken == "pears" and its_value == 3)
