--!strict
local orchard = require("./orchard/native")
local basket = orchard.Basket.new()
basket.new()
orchard.Basket.count(orchard.Seed.new())
basket:add_all(orchard.stamp())
for sprout in orchard.Bed.new(1) do
    local _: number = sprout
end
for fruit in basket do
    fruit:number()
end
local _ = orchard.windfall(1):days()
local pantry: orchard.Pantry<string, number> = orchard.Pantry.new()
pantry:insert(1, 2)
for name, number in pantry do
    local _: number = name
end
