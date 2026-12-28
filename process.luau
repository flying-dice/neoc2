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
local bad = { [1]=1, [2]=1.5, [3]="pears", [4]="", [5]=buffer.create(1), [6]=true, [7]={}, [8]=function() end, [9]=vector.zero, [11]="a\0b", [12]=1e100, [13]=false, [14]="\0b", [15]="X=Y" } :: {any}
for k = 1, 15 do local v = bad[k] local n = `{k} {show(v)}`
	try("run " .. n, run, v)
	try("run1 " .. n, run, { v })
	try("run arg " .. n, run, { "echo", v })
	try("run arg3 " .. n, run, { "echo", v, "z" })
	try("run opt " .. n, run, { "echo", "hi" }, v)
	try("system " .. n, system, v)
	try("system opt " .. n, system, "echo hi", v)
	for _, key in { "cwd", "stdio", "env", "system" } do
		try(`run {key} {n}`, run, { "echo", "hi" }, { [key] = v })
		try(`system {key} {n}`, system, "echo hi", { [key] = v })
	end
	try("env key " .. n, run, { "sh", "-c", "env | grep -a PEARS" }, { env = { [if v == nil then "PEARS" else v] = "PEARS" } })
	try("env value " .. n, run, { "sh", "-c", "echo $PEARS" }, { env = { PEARS = v } })
	try("env get " .. n, function() return process.env[v] end)
	try("env set " .. n, function() process.env[v] = "x" end)
	try("env set value " .. n, function() process.env.PLUMS = v return process.env.PLUMS end)
	try("env called " .. n, function() return process.env(v) end)
end
try("run()", run) try("system()", system) try("run {}", run, {}) try("run bad opt+empty", run, {}, 1) try("run bad arg+opt", run, { {} }, 1)
try("run nil in middle", run, { "echo", "a", nil, "b" } :: any) try("run named", run, { "echo", "a", x = "b" } :: any) try("run named only", run, { x = "echo" } :: any)
try("run bad named", run, { "echo", "a", x = {} } :: any)
try("missing program", run, { "/no/such" }) try("missing in path", run, { "nosuchprogram" }) try("not executable", run, { "/etc/passwd" }) try("folder", run, { "/tmp" })
try("missing cwd", run, { "pwd" }, { cwd = "/no/such" }) try("cwd", run, { "pwd" }, { cwd = "/usr" }) try("relative cwd", run, { "pwd" }, { cwd = "../.." }) try("cwd file", run, { "pwd" }, { cwd = "/etc/passwd" }) try("cwd ~", run, { "pwd" }, { cwd = "~" })
for _, kind in { "default", "inherit", "none", "pipe", "Default", "forward" } do try("stdio " .. kind, run, { "sh", "-c", "echo out; echo err >&2" }, { stdio = kind }) try("system stdio " .. kind, system, "echo out; echo err >&2", { stdio = kind }) end
for _, code in { 0, 1, 2, 5, 127, 128, 255, 256, 300, -1 } do try(`exit {code}`, run, { "sh", "-c", `exit {code}` }) end
for _, signal in { "TERM", "KILL", "INT", "HUP", "ABRT", "PIPE", "USR1", "QUIT", "SEGV", "ALRM" } do try(`signal {signal}`, run, { "sh", "-c", `kill -{signal} $$; sleep 0.1` }) try(`system signal {signal}`, system, `kill -{signal} $$`) end
try("system shell", system, "echo $0", { system = "bash" }) try("system shell path", system, "echo $0", { system = "/bin/sh" }) try("system no shell", system, "echo $0", { system = "nosuchshell" }) try("system shell cat", system, "echo $0", { system = "cat" })
try("system default", system, "echo $0") try("system quote", system, "echo 'a b' \"c $HOME\"") try("system lines", system, "echo a\necho b") try("system fail", system, "nosuchcmd") try("system syntax", system, "if")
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
