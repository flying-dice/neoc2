-- Calls every function of the modules that only calculate, with many arguments, and prints what each gives. Arguments: names of modules.
local process = require("@lute/process")
local function show(v, depth, seen)
	local t = typeof(v)
	if t == "string" then return string.format("%q", v) end
	if t == "number" then return string.format("%.14g", v) end
	if t == "function" or t == "thread" or t == "userdata" then return t end
	if t == "buffer" then return "buffer " .. string.format("%q", buffer.tostring(v)) end
	if t ~= "table" then return t == "nil" and "nil" or t .. " " .. (string.gsub(tostring(v), "0x%x+", "PTR")) end
	if seen[v] then return "again" end
	if depth > 5 then return "deep" end
	seen[v] = true
	local keys, by = {}, {}
	for k in next, v do local s = show(k, depth + 1, seen) table.insert(keys, s) by[s] = k end
	table.sort(keys)
	local out = {} :: any
	for _, s in keys do table.insert(out, s .. "=" .. show(rawget(v, by[s]), depth + 1, seen)) end
	seen[v] = nil
	return (table.isfrozen(v) and "frozen" or "") .. "{" .. table.concat(out, ",") .. "}" .. (getmetatable(v :: any) and "meta" or "")
end
local pool = {
	function() return nil end, function() return 0 end, function() return 3 end, function() return -1.5 end, function() return 12 end, function() return 0 / 0 end, function() return true end,
	function() return "" end, function() return "a/b/../c.txt" end, function() return "C:\\x\\y" end, function() return "return { a = 1, 'b' }" end, function() return '{"a":[1,null,"\\u00e9"]}' end,
	function() return "a = 1\n[b]\nc = 'x'" end, function() return "YWJj" end, function() return "*.txt" end, function() return "a,b" end, function() return "," end,
	function() return {} end, function() return { 1, 2, 3 } end, function() return { a = 1, b = { c = "x" } } end, function() return { "a", "b/c" } end, function() return buffer.fromstring("abc\0") end,
	function() return function(...) return ... end end, function() return function(a, b) return a == b end end,
}
local skip = { ["@std/tableext.freeze"] = false }
local count = 0
local only = process.args[3]
local function call(name, f)
	if only and name ~= only then return end
	if skip[name] then return end
	local function run(label, ...)
		count += 1
		local args = table.pack(...)
		local r = table.pack(pcall(f, ...))
		local out = {} :: any
		for i = 1, r.n do out[i] = show(r[i], 0, {}) end
		local after = {}
		for i = 1, args.n do if type(args[i]) == "table" then table.insert(after, show(args[i], 0, {})) end end
		print(name, label, table.concat(out, " "), "|", table.concat(after, " "))
	end
	run("none")
	for i, a in pool do run(tostring(i), a()) end
	for i, a in pool do for j, b in pool do run(i .. "," .. j, a(), b()) end end
	for i, a in pool do for _, j in { 3, 8, 9, 18, 23 } do for _, k in { 2, 3, 16, 19, 24 } do run(i .. "," .. j .. "," .. k, a(), pool[j](), pool[k]()) end end end
end
local function walk(path, value, depth, seen)
	if type(value) == "function" then call(path, value) return end
	if type(value) ~= "table" or depth > 2 or seen[value] then return end
	seen[value] = true
	local keys = {} for k in next, value do if type(k) == "string" then table.insert(keys, k) end end table.sort(keys)
	for _, k in keys do walk(path .. "." .. k, rawget(value, k), depth + 1, seen) end
	local meta = getmetatable(value :: any) if type(meta) == "table" then walk(path .. "<meta>", meta, depth + 1, seen) end
end
for i = 2, 2 do local name = process.args[i] walk(name, (require)(name), 0, {}) end
print("calls", count)
