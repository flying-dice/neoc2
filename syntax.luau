local luau = require("@lute/luau")
local fs = require("@lute/fs")
local n = 0
local function sum(h, s) for i = 1, #s do h = (h * 31 + string.byte(s, i)) % 4294967291 end return h end
local function dump(v, seen, depth)
	local t = type(v)
	if t ~= "table" then return if t=="string" then string.format("%q", v) else tostring(v) end
	if seen[v] then return "#" .. seen[v] end
	seen.n += 1 seen[v] = seen.n
	local keys = {}
	local odd = 0 for k in next, v do if type(k) == "userdata" then odd += 1 else table.insert(keys, k) end end
	table.sort(keys, function(a, b) if type(a) == type(b) then return a < b end return type(a) == "number" end)
	local out = { "{" , if table.isfrozen(v) then "" else "!", if getmetatable(v) then "m" else "", "" }
	for _, k in keys do table.insert(out, tostring(k) .. "=" .. dump(rawget(v, k), seen, depth + 1)) end
	table.insert(out, "}")
	return table.concat(out, " ")
end
local function try(name, f, ...)
	n += 1
	local r = table.pack(pcall(f, ...))
	if not r[1] then print(n, name, "ERR", (string.gsub(tostring(r[2]), "^[^:]*:%d+: ", ""))) return end
	local d = dump(r[2], { n = 0 }, 0)
	print(n, name, r.n, #d, sum(7, d), if #d < 300 then d else "")
end
local function walk(dir)
	local names = {}
	for _, e in fs.listdir(dir) do table.insert(names, e) end
	table.sort(names, function(a, b) return a.name < b.name end)
	for _, e in names do
		local p = dir .. "/" .. e.name
		if (e.type == "dir" or e.type == "directory") then walk(p)
		elseif string.sub(e.name, -5) == ".luau" or string.sub(e.name, -4) == ".lua" then
			local h = fs.open(p, "r") local s = fs.read(h) fs.close(h)
			if #s < 150000 then try(string.sub(p, -50), luau.parse, s) end
		end
	end
end
for _, d in { "lute/tests", "lute/lute", "lute/examples", "luau/tests/conformance", "luau/bench" } do pcall(walk, "/home/user/wt/vendor/" .. d) end
local pieces = { "a","1","0x1F","0b101","1_000","1e5",".5","1.","'x'",'"y\\n"',"[[z]]","[==[q]==]","`a{b}c`","`a`","``","`{a}{b}`","nil","true","false","...","{}","{1,2;3}","{a=1,[b]=2,}","a.b","a[b]","a:b()","a'x'","a{}","(a)","((a))","-a","not a","#a","a+b","a//b","a..b..c","a^b^c","a and b or c","a==b","a~=b","if a then b else c","if a then b elseif c then d else e","function() end","function(a,b,...) return a end","function(a: number, ...: string): number end","a::number","a :: {b:c}?","f()()","f(...)","function<T>(a:T):T end","@native function() end","a\n+\nb","--[[x]] a --y\n","a --[[z","'","[[","a b","1 2","","  ","\\","a.","{a=}","(","`{","1..2","0x","1e","'\\q'","'\\u{41}'","'\\x4'","9007199254740993","1e999","0xffffffffffffffffff","a<<b>>()","a?","-1","- -1","not not a","a<b<c" }
for _, p in pieces do try("expr " .. p, luau.parseExpr, p) try("ret " .. p, luau.parse, "return " .. p) try("call " .. p, luau.parse, "local x = " .. p .. "\n-- end") end
local types = { "number","a.b","a.b<c>","number?","number??","a|b","|a|b","a&b","a?|b","{}","{number}","{a:b}","{a:b,c:d;}","{[string]:number}","{read a:b, write c:d}","(a)->b","(a:b,...c)->...d","()->()","typeof(a)","'x'","true","nil","(a)","a<b...>","a<(b,c)>","<T>(T)->T","<T...>(T...)->T...","{ [ 'x' ]: number }","{read [string]:number}","(a)?","((a)->b)?" }
for _, t in types do try("type " .. t, luau.parse, "type X = " .. t) try("ltype " .. t, luau.parse, "local x: " .. t .. " = 1") try("gtype " .. t, luau.parse, "export type X<T = " .. t .. "> = T") end
local stats = { "local a","local a,b=1,2","a=1","a,b=1,2","a+=1","a..='x'","a//=2","do end","do local a end","while a do end","while a do break end","while a do continue end","repeat until a","if a then end","if a then elseif b then else end","for i=1,2 do end","for i=1,2,3 do end","for i:number=1,2 do end","for a,b in c do end","for a:b in c do end","function a() end","function a.b:c() end","local function a() end","@native function a() end","@checked local function a() end","@[deprecated] function a() end","@[deprecated {use='x'}] function a() end","return","return 1,2","return;","a();","type function f() end","export type function f(a) end","declare x: number","goto a","local a <const> = 1","const a = 1","class A end","f() g()","local a = 1; local b = 2","#!/bin/lute\nreturn 1","--!strict\nreturn 1","local a, a = a, a","local x = 1 local x = x","\nlocal\ta\r\n","return function(self) end","local function f<T, U...>(a: T, ...: U...): (T, U...) end","type A<T, U = T, V... = ...any> = T","break","continue","local a = ","end","local 1","for","if a","x","1","'a'" }
for _, s in stats do try("stat " .. s, luau.parse, s) try("stat2 " .. s, luau.parse, "-- c\n" .. s .. "\n--[[d]]\n") end
local bad = { 1, 1.5, true, {}, buffer.create(1), vector.zero, "a\0b", "1\0 2", "", "\255\254", newproxy() } :: { any }
for i, b in bad do for name, f in { a = luau.parse, b = luau.parseExpr } do try(`bad {name} {i}`, f, b) end end
try("none", luau.parse) try("none", luau.parseExpr) try("nil", luau.parse, nil) try("many", luau.parseExpr, "a", 1, 2)
-- span
local S = luau.span.create
local vals = { 0, 1, -1, 1.5, 2^31-1, 2^31, 2^32-1, 2^32, "3", "x", true, {}, 0/0 } :: { any }
for i, v in vals do for _, k in { "beginLine", "beginColumn", "endLine", "endColumn" } do local s = { beginLine=1, beginColumn=1, endLine=1, endColumn=1 } :: any s[k] = v try(`span {i} {k}`, S, s) end end
try("span", S) try("span", S, nil) try("span", S, {}) try("span", S, 5) try("span", S, {}, 1) try("span", S, setmetatable({}, { __index = function(_, k) return 7 end }))
local function sp(a,b,c,d) return S({ beginLine=a, beginColumn=b, endLine=c, endColumn=d }) end
for a = 1, 2 do for b = 1, 2 do for c = 1, 2 do for d = 1, 2 do local x, y = sp(a,b,c,d), sp(1,2,2,1) print(x < y, y < x, pcall(function() return x <= y end)) print(pcall(function() return x == y end)) end end end end
print(getmetatable(sp(1,1,1,1)) ~= nil, table.isfrozen(getmetatable(sp(1,1,1,1))), pcall(function() return sp(1,1,1,1) < ({} :: any) end)) print(pcall(function() return sp(1,1,1,1) < (5 :: any) end))
-- compile, load
local C = luau.compile
print(typeof(C("return 1")), type(C("")), (C("return 1") :: any).x)
for _, k in { "optimizationlevel", "debuglevel", "coveragelevel" } do for _, v in { 0, 1, 2, 3, -1, 1.7, "2", "x", true, 100 } :: { any } do
	n += 1 local ok, r = pcall(function() return (C("local a = 1 return a + 1, function(b) return b + a end", { [k] = v }) :: any).bytecode end) print(n, k, tostring(v), ok, if ok then #r else r, if ok then sum(7, r) else "") end end
for _, s in { "return 1", "return +", "x", "", "\0", "return 1 \0 2", "return '\0'" } do local r = C(s) :: any print(string.format("%q", s), #r.bytecode, sum(7, r.bytecode)) print(pcall(luau.load, r, "=c")) end
for i, b in bad do print(i, pcall(function() return typeof(C(b)) end)) print(i, pcall(luau.load, b, "x")) local ok, f = pcall(luau.load, C("error('e')"), b) print(ok, if ok then select(2, pcall(f)) else f) print(i, pcall(function() return typeof(C("return 1", b)) end)) print(i, pcall(function() return typeof(luau.load(C("return x"), "=c", b)) end)) print(i, pcall(function() return (C("") :: any)[b] end)) end
print(pcall(C)) print(pcall(luau.load)) print(pcall(luau.load, C(""))) print(pcall(function() local c = C("") :: any c.bytecode = 1 end)) print(pcall(function() return #(C("") :: any) end)) print(getmetatable(C("")) ~= nil)
print(luau.load(C("return x, y"), "=c", { x = 1 })()) print(luau.load(C("return ..."), "=c")(1, 2)) print(pcall(luau.load(C("error('hey')"), "@/a/b.luau"))) print(pcall(luau.load(C("error('hey')"), "print(1)\nx")))
print(pcall(luau.load(C("return math.abs(-1), print ~= nil, _G ~= nil, getfenv ~= nil"), "=c")))
-- resolve
local function r(a, b) n += 1 print(n, tostring(a), tostring(b), pcall(luau.resolveModule, a, b)) end
local D = "/home/user/wt/vendor/lute/tests/std/"
for _, from in { "@" .. D .. "fs.test.luau", "@" .. D .. "path/x.luau", "=x", "", "@", "x", "@/nope.luau", "@@std/fs", "@./x.luau", "@" .. D, 5, true } :: { any } do for _, name in { "./io.test", "./io.test.luau", "../std/io.test", "@std/fs", "@lute/fs", "@self", "@self/x", "@nope/x", "./nope", "io.test", "", ".", "./", "/abs", "../../examples/args", 5, {}, "./io.test\0x" } :: { any } do r(name, from) end end
print(pcall(luau.resolveModule)) print(pcall(luau.resolveModule, "x"))
local keys = {} for k in luau :: any do table.insert(keys, k) end table.sort(keys) print(table.concat(keys, " "), table.isfrozen(luau), table.isfrozen(luau.span))
