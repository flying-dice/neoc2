--!strict
local shop = require("../target/debug/neoc/shop/native")
assert(shop.add(2, 3) == 5)
assert(shop.first_word("red pears") == "red")
assert(shop.first_word("") == nil)
assert(shop.greet("Ada") == "Hello, dear Ada")
local ok, e = pcall(shop.read, "missing")
print(ok, (e :: any).code, (e :: any).message)
print(pcall(shop.add :: any, "x", 1))
