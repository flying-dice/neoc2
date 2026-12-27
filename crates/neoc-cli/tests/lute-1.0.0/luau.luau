-- Prints what is easy to get wrong in `@lute/luau`, a line for each. `luau-expected.txt` is what Lute 1.0.0 printed, `luau-differences.txt` where neoc differs, and `lute_reference.rs` compares. To make `luau-expected.txt` again, with
-- Lute 1.0.0 for Linux on x86-64:
--   lute luau.luau >luau-expected.txt
local luau = require("@lute/luau")

-- The fields in the order of their names. This never shows spans and whitespace. `show_places_of_body` is for one kind of span, and
-- `luau-trees.luau` compares all of them, and all whitespace.
local function dump(value: any, seen: { [any]: boolean }): string
	if type(value) ~= "table" then
		return tostring(value)
	elseif seen[value] then
		return "<again>"
	end
	seen[value] = true
	local fields = {}
	for key, inside in value do
		if key ~= "location" and key ~= "leadingTrivia" and key ~= "trailingTrivia" and key ~= "lineOffsets" then
			table.insert(fields, { if type(key) == "userdata" then `<address of {inside.name.text}>` else tostring(key), inside })
		end
	end
	table.sort(fields, function(one, other) return one[1] < other[1] end)
	local texts = {}
	for _, field in fields do table.insert(texts, `{field[1]}={dump(field[2], seen)}`) end
	return `\{{table.concat(texts, ", ")}}`
end
local function show_tree(source: string, parse: (string) -> any)
	local ok, result = pcall(parse, source)
	print(`{string.gsub(source, "\n", " ")} => {if ok then dump(result, {}) else result}`)
end

-- A text in double brackets as a type. Lute gives it no name for its quotes, and then puts each part one table too far out. A second one in
-- the same source is an error or a crash in Lute, so it is not here.
for _, source in {
	"type T = [[a]]", "type T = [[a]]\nlocal x = 1", "type T = [[a]] | 'b'", "type T = [[a]]?", "type T = ([[a]])", "type T = {[[a]]}",
	"type T = { x: [[a]] }", "type T = { [ [[a]] ]: number }", "type T<U = [[a]]> = U", "type T = X<[[a]]>", "type T = ([[a]], number) -> ()",
	"local x: [[a]] = nil", "local function f(x: [[a]]) end", "local function f(): [[a]] end", "return x :: [[a]]", "for x: [[a]] in y do end",
	"if a then type T = [[a]] end",
} do
	show_tree(source, luau.parse)
end
for _, source in { "x :: [[a]]", "(x :: [[a]])", "function(a: [[a]]) return a end" } do show_tree(source, luau.parseExpr) end

-- Where the `do` block and what is in it begin and end.
local function show_places_of_body(source: string)
	local body = (luau.parse(source) :: any).root.statements[1].body
	local places = {}
	for _, node in { body, body.statements[1] } do
		local at = node.location
		table.insert(places, `{at.beginLine}:{at.beginColumn} to {at.endLine}:{at.endColumn}`)
	end
	print(`the body of {string.gsub(source, "\n", " ")} => {table.concat(places, ", ")}`)
end
for _, source in {
	"do @[native] function f() end end", "do @[native] local function f() end end", "do @native function f() end end",
	"do\n@[native]\nfunction f() end\nlocal x = 1 end", "do local f = @[native] function() end end", "do f() end",
} do
	show_places_of_body(source)
end

-- The table for a source has each local under its address too.
show_tree("local a = 1", luau.parse)
local count = 0
for key in luau.parse("local a, b = 1 local function f(x) return a, x end") :: any do
	if type(key) == "userdata" then count += 1 end
end
print(`addresses => {count}`)

-- Luau looks up a name such as `math.max` once, when it loads the source.
local function load(source: string, environment: any?): any return luau.load(luau.compile(source), "text", environment) end
local ask = load("return math.max(1, 2), floor, pears")
print("before =>", ask())
print("a global of a loaded source =>", load("pears = 5 return pears")())
print("another loaded source =>", ask())
print("this script =>", pears)
load("math = { max = function() return 'other' end }")()
print("math replaced, loaded before =>", ask())
print("math replaced, loaded after =>", load("return math.max(1, 2)")())
print("math replaced, this script =>", math.max(1, 2))
print("in a loop =>", load("return function(n) local x = 0 for i = 1, n do x = math.max(x, i) end return x end")()(3))
print("an environment =>", load("return math.max(1, 2)", { math = { max = function() return "own" end } })())

-- What is missing between two items of a table, for which the words of the error depend on the version of Luau, see `luau-differences.txt`.
local function flat(problem: any): string return (string.gsub(string.gsub(tostring(problem), "\n", " "), "\r", "\\r")) end
for _, source in { "{a=1 b=2}", "{\n\ta=1\n\tb=2}", "{a=1, b=2 [3]=c}", "{a b}", "{1 2}", "{'a' 'b'}", "{a=1; b=2,}", "{f() + }" } do
	local ok, problem = pcall(luau.parseExpr, source)
	print(`the table {flat(source)} => {if ok then "a tree" else flat(problem)}`)
end

-- Where Lute says that a function starts.
for _, source in {
	"@[native] local function f()", "  @[ native, checked] local function f()", "@[native] const function f()", "@native local function f()",
	"@checked @[native] local function f()", "@[native] @checked local function f()", "@[native] function f()", "@[native]\nlocal function f()",
	"@[native] local function f()\nend end", "@[native] local function f(\n)", "return @[native] function()", "\n\n;@[native] local function f()",
	"@[\rnative] local function f()", "@[\t\v\f native] local function f()", "@[ --[[ [checked] ]] native] local function f()", "\r@[native] local function f()",
	"@[ -- why\rnative] local function f()",
} do
	local _, problem = pcall(luau.parse, source)
	local _, problem_of_compiled = pcall(function() return load(source) end)
	print(`the function {flat(source)} => {flat(problem)}, {flat(problem_of_compiled)}`)
end

-- Our Luau has no whole numbers of 64 bits, but the words for a wrong one. A right one, such as `1i`, is an error only here.
for _, source in {
	"1.5i", "0b2i", "0xi", "1ii", ".5i", "00x1i", "0X_i", "9223372036854775808i", "0xFFFFFFFFFFFFFFFFFi", "0b1" .. string.rep("0", 64) .. "i",
	"99999999999999999999.5i", "1I", "1.5x", "{\n1,\n  2.5i, 3x, -1__.5_i }",
} do
	local _, problem = pcall(luau.parseExpr, source)
	local _, problem_of_compiled = pcall(function() return load("return " .. source) end)
	print(`the number {flat(source)} => {flat(problem)}, {flat(problem_of_compiled)}`)
end

-- The bytecode is that of another version of Luau than Lute's. So each one gets a number, in the order in which they first come, and what has the same
-- number is the same bytecode.
for _, name in { "optimizationlevel", "debuglevel", "coveragelevel" } do
	local first, count = {}, 0
	for _, level in { 0, 1, 2, -1, 3, 1.9, -0.5, 2 ^ 31 - 1, 2 ^ 31, -2 ^ 31, 2 ^ 32 + 2, 2 ^ 53, 1e300, math.huge, -math.huge, 0 / 0, "2", "x", false } :: { any } do
		local ok, result = pcall(luau.compile, "local a = { f() } if a then return a end g(1 + 2)", { [name] = level })
		if ok then
			if first[result.bytecode] == nil then
				count += 1
				first[result.bytecode] = count
			end
			result = `bytecode {first[result.bytecode]}`
		end
		print(`{name} {level} => {result}`)
	end
end
local failing = setmetatable({}, { __index = function() error("the options were read", 0) end })
print("a wrong source before wrong options =>", pcall(luau.compile, {}, failing))
print("wrong options =>", pcall(luau.compile, "", failing))
