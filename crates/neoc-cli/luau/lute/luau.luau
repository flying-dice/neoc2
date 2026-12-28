--!strict
--!optimize 1
-- `@lute/luau`. `typeofModule` is not here yet, because it needs Luau's type checker. The other
-- differences from Lute 1.0.0 are at the top of `crates/luau-sys/src/syntax.cpp`, and those of `resolveModule` in
-- `crates/neoc-cli/tests/lute-1.0.0/luau-resolve-differences.txt`.
local luau = require("@neoc/luau")

return table.freeze({
	span = table.freeze({ create = luau.create }),
	parse = luau.parse,
	parseExpr = luau.parseExpr,
	compile = luau.compile,
	load = luau.load,
	resolveModule = luau.resolveModule,
})
