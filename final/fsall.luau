local fs, sfs, path = require("@lute/fs"), require("@std/fs"), require("@std/path")
local function show(v, d)
	d = d or 0
	if type(v) == "string" then return string.format("%q", v) end
	if type(v) ~= "table" then return (string.gsub(tostring(v), "0x%x+", "PTR")) end
	if d > 4 then return "deep" end
	local ks = {} for k in next, v do table.insert(ks, tostring(k)) end table.sort(ks)
	local o = {} for _, k in ks do local x = rawget(v, k) if x == nil then x = rawget(v, tonumber(k)) end
		if string.find(k, "At$") or k == "created" or k == "modified" or k == "accessed" then x = typeof(x) end table.insert(o, k .. "=" .. show(x, d + 1)) end
	return "{" .. table.concat(o, ",") .. "}"
end
local function sortlist(r) for i = 2, r.n do local t = r[i] if type(t) == "table" and #t > 1 and type(t[1]) == "table" and rawget(t[1], "name") then table.sort(t, function(a, b) return a.name < b.name end) end end end
local function state(p, out, depth)
	local ok, list = pcall(fs.listdir, p) if not ok then return end
	table.sort(list, function(a, b) return a.name < b.name end)
	for _, e in list do local q = p .. "/" .. e.name local ok2, kind = pcall(fs.type, q)
		local text = ""
		if ok2 and kind == "file" then local f = fs.open(q, "r") text = fs.read(f) fs.close(f) end
		table.insert(out, q .. ":" .. e.type .. ":" .. #text .. ":" .. string.sub(text, 1, 20)) if kind == "dir" and e.type == "dir" and depth < 4 then state(q, out, depth + 1) end end
end
local function reset()
	if fs.exists("w") then sfs.removeDirectory("w", { recursive = true }) end
	fs.mkdir("w") fs.mkdir("w/d") fs.mkdir("w/e") local f = fs.open("w/f", "w") fs.write(f, "hello\0world") fs.close(f) f = fs.open("w/d/g", "w") fs.write(f, "deep") fs.close(f) fs.symlink("f", "w/s") fs.symlink("nowhere", "w/b")
end
local function step(name, f, ...)
	reset()
	local r = table.pack(pcall(f, ...)) sortlist(r)
	local o = {} for i = 1, r.n do o[i] = show(r[i]) end
	local s = {} state("w", s, 0) print(name, table.concat(o, " "), "|", table.concat(s, " "))
end
local paths = { "w/f", "w/d", "w/e", "w/s", "w/b", "w/new", "w/new/x", "w/f/x", "w/d/g", "w/d/../f", "w//f", "w/e/", "w/f/", "", "w/a\0b", string.rep("n", 300) }
local modes = { "r", "w", "x", "a", "r+", "w+", "x+", "a+", "rb", "", "z" }
for _, p in paths do
	for _, m in modes do step("open " .. p .. " " .. m, function() local h = fs.open(p, m :: any) local a = table.pack(pcall(fs.read, h)) local b = table.pack(pcall(fs.write, h, "XY")) local c = table.pack(pcall(fs.read, h)) fs.close(h) return a, b, c end) end
	step("open " .. p, function() local h = fs.open(p) local t = fs.read(h) fs.close(h) return t end)
	for _, name in { "remove", "rmdir", "mkdir", "stat", "type", "exists", "listdir" } do step(name .. " " .. p, (fs :: any)[name], p) end
	for _, q in paths do for _, name in { "link", "symlink", "copy" } do step(name .. " " .. p .. " " .. q, (fs :: any)[name], p, q) end end
	for name, f in sfs :: any do if type(f) == "function" and name ~= "watch" and name ~= "tempdir" then end end
end
local names = {} for name, f in sfs :: any do if type(f) == "function" and name ~= "watch" then table.insert(names, name) end end table.sort(names)
for _, name in names do for _, p in paths do if p ~= "" then
	for i, q in { nil :: any, "r", "w/new", "w/e", "text", { recursive = true }, { makeParents = true }, { recursive = false }, 3 } do step("std " .. name .. " " .. p .. " " .. i, (sfs :: any)[name], p, q) end step("std1 " .. name .. " " .. p, function() local r = (sfs :: any)[name](p) if type(r) == "function" then local all = {} local e = r() while e do table.insert(all, tostring(e)) e = r() end table.sort(all) return all end return r end)
	step("stdp " .. name .. " " .. p, function() return (sfs :: any)[name](path.parse(p)) end) end end end
for _, v in { 3, true, {} , print, buffer.fromstring("w/f") } :: { any } do for _, name in { "open", "read", "write", "close", "remove", "rmdir", "mkdir", "stat", "type", "exists", "listdir", "link", "symlink", "copy" } do step("bad " .. name .. " " .. type(v), (fs :: any)[name], v) step("bad2 " .. name .. " " .. type(v), (fs :: any)[name], "w/f", v) end end
print("end")
