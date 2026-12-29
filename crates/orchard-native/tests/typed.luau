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
