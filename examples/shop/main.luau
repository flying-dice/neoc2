--!strict
-- From the folder of this repository: cargo build -p shop && neoc --allow shop examples/shop/main.luau
local shop = require("../../target/debug/neoc/shop/native")

print(shop.first_word("red pears")) --> red

local price, left = shop.prices.buy(100, 30, 2)
print(price, left) --> 60 40

local _, problem: any = pcall(shop.read, "missing.txt")
print(problem.code) --> not_found
