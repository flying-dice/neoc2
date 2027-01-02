--!strict
-- cargo build && neoc --allow shop main.luau
-- If `CARGO_TARGET_DIR` is set, as in the dev container of neoc: cargo build --target-dir target
local shop = require("./target/debug/neoc/shop/native")

print(shop.first_word("red pears")) --> red

local price, left = shop.prices.buy(100, 30, 2)
print(price, left) --> 60 40

local _, problem: any = pcall(shop.read, "missing.txt")
print(problem.code) --> not_found
