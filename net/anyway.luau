local net = require("@lute/net") local task = require("@lute/task")
local function try(u, act)
	local log = {} local add = function(s) table.insert(log, s) end
	local ok, w = pcall(net.client.websocket, "http://127.0.0.1:18360" .. u, { onopen = function() add("open") end, onmessage = function(m) add("message " .. tostring(m)) end, onerror = function(e) add("error " .. e) end, onclose = function(c, r) add(`close {c} {r}`) end })
	if ok and act then add((function() local r = table.pack(pcall(w.send, w, "x")) return `send {r.n} {tostring(r[2])}` end)()) if act == 2 then add("close " .. tostring(pcall(w.close, w))) end end
	task.wait(0.4)
	if ok and act then add((function() local r = table.pack(pcall(w.send, w, "x")) return `send {r.n} {tostring(r[2])}` end)()) end
	print(`\n{u} {act}`, ok, if ok then "" else w, table.concat(log, " | "))
end
for _, u in { "/keep", "/late", "/drop", "/close", "/until", "/302", "/500" } do try(u) end
try("/keep", 1) try("/keep", 2) try("/drop", 1)
