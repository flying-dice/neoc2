--!strict
-- `@lute/luau`. `typeofModule` is not here yet, because it needs Luau's type checker.
local luau = require("@neoc/luau")

return table.freeze({
	span = table.freeze({ create = luau.create_span }),
	parse = luau.parse,
	parseExpr = luau.parse_expression,
	compile = luau.compile,
	load = luau.load,
	resolveModule = luau.resolve_module,
})
