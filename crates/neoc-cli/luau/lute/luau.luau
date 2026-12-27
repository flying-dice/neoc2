--!strict
--!optimize 1
-- `@lute/luau`. `resolveModule` is not here yet, and `typeofModule` neither, because it needs Luau's type checker. The other
-- differences from Lute 1.0.0 are at the top of `crates/luau-sys/src/syntax.cpp`.
local luau = require("@neoc/luau")

return table.freeze({
	span = table.freeze({ create = luau.create }),
	parse = luau.parse,
	parseExpr = luau.parseExpr,
	compile = luau.compile,
	load = luau.load,
})
