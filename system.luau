local s = require("@lute/system") local process = require("@lute/process")
local function try(name, f, ...) local r = table.pack(pcall(f, ...)) for i = 2, r.n do r[i] = tostring(r[i]) end print(name, table.concat(r, " ", 2, r.n)) end
local ks = {} for k, v in s do table.insert(ks, k .. ":" .. type(v)) end table.sort(ks) print(table.concat(ks, " "), table.isfrozen(s))
print(s.os, s.arch) try("host", s.hostName) try("threads", s.threadCount) try("total", s.totalMemory) try("cpus", function() return #s.cpus(), s.cpus()[1].model, type(s.cpus()[1].speed) end)
try("cpu", function() local c = s.cpus()[1] local k = {} for n in c do table.insert(k, n) end for n in c.times do table.insert(k, n) end table.sort(k) return table.concat(k, " "), c.speed end)
for _, name in { "TMPDIR", "TMP", "TEMP", "TEMPDIR" } do process.env[name] = nil end
try("none", s.tmpdir) for _, name in { "TEMPDIR", "TEMP", "TMP", "TMPDIR" } do process.env[name] = "/" .. name try(name, s.tmpdir) end
for _, v in { "", "/", "/a/", "/a//", "a", "a/" } do process.env.TMPDIR = v try("tmp " .. v, s.tmpdir) end
try("args", s.tmpdir, 1, 2)
