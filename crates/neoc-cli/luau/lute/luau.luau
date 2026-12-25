--!strict
-- `@lute/luau`.
local luau = require("@neoc/luau")

return table.freeze({
	span = table.freeze({ create = luau.create_span }),
	parse = luau.parse,
	parseExpr = luau.parse_expression,
	compile = luau.compile,
	load = luau.load,
	resolveModule = luau.resolve_module,
	typeofModule = luau.type_of_module,
})
