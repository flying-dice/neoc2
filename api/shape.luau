-- Prints every module of Lute's library with all that is in it. Run with `lute shape.luau` and `neoc -A shape.luau`, and compare.
local modules = {
	"@lute/crypto", "@lute/fs", "@lute/io", "@lute/luau", "@lute/net", "@lute/net/client", "@lute/net/server", "@lute/process", "@lute/system", "@lute/task", "@lute/time", "@lute/vm",
	"@std/fs", "@std/io", "@std/json", "@std/luau", "@std/net", "@std/path", "@std/path/posix", "@std/path/win32", "@std/process", "@std/stringext", "@std/syntax",
	"@std/syntax/parser", "@std/syntax/printer", "@std/syntax/query", "@std/syntax/utils", "@std/syntax/utils/trivia", "@std/syntax/visitor", "@std/system", "@std/system/platform", "@std/tableext", "@std/task",
	"@std/test", "@std/test/assert", "@std/test/env", "@std/test/failure", "@std/test/reporter", "@std/test/runner", "@std/time", "@std/time/duration",
	"@batteries/base64", "@batteries/cli", "@batteries/collections/deque", "@batteries/difftext", "@batteries/glob", "@batteries/pp", "@batteries/result", "@batteries/richterm", "@batteries/toml",
}
local function show(path, value, depth)
	print(path, typeof(value), type(value) == "table" and table.isfrozen(value))
	if type(value) ~= "table" or depth > 3 or path == "@lute/process.env" or path == "@lute/process.args" then return end
	local keys = {}
	for key in value do table.insert(keys, tostring(key)) end
	table.sort(keys)
	for _, key in keys do show(path .. "." .. key, rawget(value, key), depth + 1) end
	local metatable = getmetatable(value)
	if type(metatable) == "table" then show(path .. "<meta>", metatable, depth + 1) end
end
for _, name in modules do
	local ok, found = pcall(require, name)
	if ok then show(name, found, 0) else print(name, "NOT LOADED", (string.match(tostring(found), "^[^\n]*"))) end
end
