--!strict
local orchard = require("./orchard/native")
local basket = orchard.Basket.new()
basket.new()
orchard.Basket.count(orchard.Seed.new())
basket:add_all(orchard.stamp())
