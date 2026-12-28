-- What `typeofModule` says about modules of many kinds, about each module of Lute's library, and about configurations. `luau-types-expected.txt` is
-- what Lute 1.0.0 printed, `luau-types-differences.txt` where neoc differs, and `lute_reference.rs` compares. To make
-- `luau-types-expected.txt` again, with Lute 1.0.0 for Linux on x86-64:
--   TMPDIR=$(mktemp -d) lute luau-types.luau >luau-types-expected.txt
local crypto = require("@lute/crypto") :: any
local luau = require("@lute/luau")
local files = require("./resolve-files")
local ROOT = files.ROOT

-- A table with a type in it that is the type around it has `<up>` there.
local function show(value: any, around: { [any]: boolean }): string
	if type(value) ~= "table" then
		return tostring(value)
	end
	if around[value] then
		return "<up>"
	end
	around[value] = true
	local keys = {}
	for key in value do
		table.insert(keys, key)
	end
	table.sort(keys, function(a, b)
		return tostring(a) < tostring(b)
	end)
	local fields = {}
	for _, key in keys do
		table.insert(fields, `{key}={show(value[key], around)}`)
	end
	around[value] = nil
	return `\{{table.concat(fields, ",")}}`
end

local function try(name: string, path: string)
	local _, answer = pcall(luau.typeofModule, path)
	local text = show(answer, {})
	if #text > 1000 then
		local bytes = {}
		for place = 0, 15 do
			table.insert(bytes, string.format("%02x", buffer.readu8(crypto.digest(crypto.hash.sha256, text), place)))
		end
		text = `{string.sub(text, 1, 200)}... {#text} bytes, {table.concat(bytes)}`
	end
	print(`{name} => {text}`)
end

local LIBRARY = {
	["@std"] = {
		"", "/assert", "/fs", "/io", "/json", "/luau", "/net", "/path", "/process", "/stringext", "/syntax/parser", "/syntax/printer", "/syntax/query",
		"/syntax/visitor", "/system", "/tableext", "/task", "/test", "/time", "/time/duration", "/none", "/path/init", "/path/posix", "/../std/path",
	},
	["@lute"] = {
		"", "/crypto", "/fs", "/io", "/luau", "/net", "/net/client", "/net/server", "/process", "/system", "/task", "/time", "/vm", "/none", "/net/init",
	},
	["@batteries"] = { "", "/toml" },
	["@STD"] = { "/path" },
	["@neoc"] = { "/luau" },
	["@internal"] = { "/errors" },
	["@rust"] = { "/lute" },
}

local PEARS = [[--!strict
export type Pear = { price: number }
return { a = 1, f = function(pear: Pear): string return "" end }]]
local OF_ANY_MODE = "local price = 3 return price"
local STRICT = [[{ "languageMode": "strict" }]]
local STRICT_IN_LUAU = [[return { luau = { languagemode = "strict" } }]]
local ALIASES = [[{ "aliases": {
	"pears": "../pears", "path": "@std/path", "more": "@lute", "std": "../pears", "again": "@pears", "batteries": "../pears", "toml": "@batteries/toml"
} }]]
local MODULES = {
	["/pears.luau"] = PEARS,
	["/no-mode.luau"] = "return require('./pears')",
	["/nothing.luau"] = "",
	["/no-result.luau"] = "local price = 3",
	["/first-line.luau"] = "#!/usr/bin/env lute\n--!strict\nreturn 3",
	["/only-first-line.luau"] = "#!/usr/bin/env lute",
	["/requires-first-line.luau"] = "--!strict\nreturn require('./first-line')",
	["/wrong.luau"] = "return (",
	["/requires-wrong.luau"] = "--!strict\nreturn require('./wrong')",
	["/wrong-types.luau"] = "--!strict\nlocal price: string = 3\nreturn price",
	["/round-1.luau"] = "--!strict\nlocal first = require('./first-line')\nlocal other = require('./round-2')\nreturn first",
	["/round-2.luau"] = "--!strict\nreturn require('./round-1')",
	["/itself.luau"] = "--!strict\nreturn require('./itself')",
	["/several.lua"] = PEARS,
	["/several.luau"] = PEARS,
	["/requires-several.luau"] = "--!strict\nreturn require('./several')",
	["/requires-none.luau"] = "--!strict\nreturn require('./none')",
	["/requires-bare.luau"] = "--!strict\nreturn require('pears')",
	["/requires-number.luau"] = "--!strict\nreturn require(3 :: any)",
	["/folder/init.luau"] = "--!strict\nreturn { own = require('@self/inside'), pears = require('./pears') }",
	["/folder/inside.luau"] = "--!strict\nreturn 'inside'",
	["/requires-folder.luau"] = "--!strict\nreturn require('./folder')",
	["/text"] = PEARS,
	["/many.luau"] = [[--!strict
type List<T> = { value: T, next: List<T>? }
local text: string = ""
return text, 1, nil, true, "a" :: "a" | "b", true :: true, (nil :: any) :: { [string]: number }, function<T, U...>(a: T, ...: U...): (T, U...) return a, ... end,
	(nil :: any) :: List<number>, setmetatable({ x = 1 }, { __index = { y = 2 } }), (nil :: any) :: { read: number, more: { string } },
	(nil :: any) :: (number & string), (nil :: any) :: ((...number) -> never), vector.create(1, 2, 3), buffer.create(1), coroutine.running(), newproxy(),
	(nil :: any) :: unknown, math.huge, string.format]],
	["/one-any.luau"] = "--!strict\nreturn ... :: any",
	["/none-strict.luau"] = "--!nonstrict\nlocal price = 3\nreturn price, price",
	["/json/.luaurc"] = STRICT,
	["/json/pears.luau"] = OF_ANY_MODE,
	["/json/inner/pears.luau"] = OF_ANY_MODE,
	["/json/other/.luaurc"] = [[{ "languageMode": "nocheck" }]],
	["/json/other/pears.luau"] = OF_ANY_MODE,
	["/json/both/.luaurc"] = [[{ "languageMode": "nocheck" }]],
	["/json/both/.config.luau"] = [[return { luau = { languagemode = "nocheck" } }]],
	["/json/both/pears.luau"] = OF_ANY_MODE,
	["/luau/.config.luau"] = STRICT_IN_LUAU,
	["/luau/pears.luau"] = OF_ANY_MODE,
	["/luau/wrong/.config.luau"] = "return {",
	["/luau/wrong/pears.luau"] = OF_ANY_MODE,
	["/luau/error/.config.luau"] = "error('no')",
	["/luau/error/pears.luau"] = OF_ANY_MODE,
	["/part/.luaurc"] = [[{ "languageMode": "strict", "pears": 3 }]],
	["/part/pears.luau"] = OF_ANY_MODE,
	["/part/before/.luaurc"] = [[{ "languageMode": "nocheck", ]],
	["/part/before/pears.luau"] = OF_ANY_MODE,
	["/aliases/.luaurc"] = ALIASES,
}
for _, alias in { "pears", "path", "path/posix", "more/fs", "more/task", "std", "std/path", "again", "batteries", "toml", "none", "self/requires-pears" } do
	MODULES[`/aliases/requires-{string.gsub(alias, "/", "-")}.luau`] = `--!strict\nreturn require("@{alias}")`
end
for name, modules in LIBRARY do
	for _, path in modules do
		MODULES[`/library/{string.gsub(name .. path, "[/.]", "-")}.luau`] = `--!strict\nreturn require("{name}{path}")`
	end
end
files.make(MODULES)

local names = {}
for name in MODULES do
	table.insert(names, name)
end
table.sort(names)
for _, name in names do
	try(name, ROOT .. name)
end
for _, path in
	{ "/pears", "/pears.lua", "/none.luau", "/text", "//pears.luau", "/./pears.luau", "/folder/../pears.luau", "/pears.luau\0", "/folder/" }
do
	try((string.gsub(path, "%z", "\\0")), ROOT .. path)
end
for _, path in { "", "@std/path", "@std/path/init.luau", "@lute/fs", "@lute/fs.luau", "~", "none.luau" } do
	try(`only {path}`, path)
end
for name, value in { ["a number"] = 3, ["a table"] = {}, ["a boolean"] = true } :: { [string]: any } do
	-- In no order, so one at a time.
	local ok, problem = pcall(luau.typeofModule, value)
	assert(ok == (name == "a number") and (ok or string.find(problem, "invalid argument #1 to 'typeofModule' (string expected", 1, true)))
end
