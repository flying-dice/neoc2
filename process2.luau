local process = require("@lute/process")
local function show(v): string
	if type(v) == "number" then return string.format("%.17g", v) end
	if type(v)=="string" then return string.format("%q", v) end
	if type(v)=="table" then
		local ks = {} for k in v do table.insert(ks, k) end table.sort(ks, function(a, b) return tostring(a) < tostring(b) end)
		local out = {} for _, k in ks do table.insert(out, tostring(k) .. "=" .. show(v[k])) end
		return (if table.isfrozen(v) then "F" else "") .. "{" .. table.concat(out, ",") .. "}"
	end
	if type(v)=="boolean" or v==nil then return tostring(v) end
	return typeof(v)
end
local function try(name, f, ...)
	local r = table.pack(pcall(function(...) return f(...) end, ...))
	local text
	if r[1] then local parts = {} for i = 2, r.n do parts[#parts+1] = show(r[i]) end text = table.concat(parts, " ")
	else text = "ERR " .. (tostring(r[2]):gsub("^[^:]*:(%d+): ", "%1 ")) end
	print(name .. " => " .. text)
end
local run, system = process.run, process.system
local bad = { [1]=1, [2]=1.5, [3]="pears", [4]="", [5]=buffer.create(1), [6]=true, [7]={}, [8]=function() end, [9]=vector.zero, [11]="a\0b", [12]=1e100, [13]=false } :: {any}
process.env.SHELL = "bash" try("SHELL bash", system, "echo $0") process.env.SHELL = "" try("SHELL empty", system, "echo $0") process.env.SHELL = nil try("SHELL nil", system, "echo $0") process.env.SHELL = "/no/such" try("SHELL missing", system, "echo $0") process.env.SHELL = "/bin/sh"
try("stdin none", run, { "cat" }, { stdio = "none" }) try("nul out", run, { "printf", "a\\0b" }) try("bytes out", run, { "printf", "\\377\\376" }) try("bytes arg", run, { "printf", "%s", "\255\254" })
try("big", function() local r = run({ "sh", "-c", "head -c 3000000 /dev/zero; head -c 2000000 /dev/zero >&2" }) return #r.stdout, #r.stderr, r.ok end)
try("env merge", run, { "sh", "-c", "echo $A $B $HOME" }, { env = { A = "1", B = "" } }) try("env =", run, { "sh", "-c", "env | grep -a '^X'" }, { env = { ["X=Y"] = "1" } }) try("env empty name", run, { "true" }, { env = { [""] = "1" } })
try("env HOME", run, { "sh", "-c", "echo $HOME" }, { env = { HOME = "/x" } }) try("env PATH", run, { "echo", "hi" }, { env = { PATH = "/no" } }) try("env PATH parent", function() local old = process.env.PATH process.env.PATH = "/no" local ok, r = pcall(run, { "echo", "hi" }) process.env.PATH = old return ok end)
try("env set =", function() process.env["A=B"] = "1" return process.env["A=B"] end) try("env set empty name", function() process.env[""] = "1" return process.env[""] end) try("env get =", function() return process.env["A=B"] end)
try("env set empty", function() process.env.E = "" return process.env.E end) try("env unset", function() process.env.E = nil return process.env.E end) try("env unset missing", function() process.env.NOPE = nil return process.env.NOPE end)
try("env utf8", function() process.env["ä"] = "ö" return process.env["ä"] end) try("env bytes", function() process.env.BYTES = "\255" return process.env.BYTES end) process.env.BYTES = nil
try("env long", function() process.env.LONG = string.rep("x", 100000) return #process.env.LONG end) process.env.LONG = nil
try("env iterated", function() process.env.QQ = "1" local n = 0 for k, v in process.env do if k == "QQ" then n += 1 assert(v == "1") end end return n end)
try("env iterate changing", function() local n = 0 for k, v in process.env do if k == "QQ" then process.env.QR = "2" end if k == "QR" then n += 1 end end return n end)
try("env pairs", function() local n = 0 for k in pairs(process.env) do n += 1 end return n end) try("env next", function() return next(process.env) end) try("env #", function() return #process.env end) try("env ipairs", function() for _ in ipairs(process.env) do return 1 end end)
try("env meta", function() return typeof(getmetatable(process.env)), type(process.env), table.isfrozen(process.env) end) try("env rawset", function() rawset(process.env, "RAW", 1) return process.env.RAW end) try("env tostring", function() return typeof(tostring(process.env)) end) try("env ==", function() return process.env == process.env end)
for _, name in { "cwd", "homedir", "execPath" } do try(name .. " type", function() return type(process[name]()) end) try(name .. " args", function() return type(process[name](1, 2)) end) end
try("cwd", process.cwd)
for _, h in { "", "/x", "relative" } do process.env.HOME = h try("homedir " .. h, process.homedir) end process.env.HOME = nil try("homedir none", process.homedir)
for _, v in { "x", {}, true } :: {any} do try("exit " .. show(v), process.exit, v) end
local ks = {} for k, x in process do ks[#ks+1] = k .. ":" .. type(x) end table.sort(ks) print(table.isfrozen(process), table.isfrozen(process.args), table.concat(ks, " "), #process.args)
