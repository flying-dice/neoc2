local net = require("@lute/net") local task = require("@lute/task")
local log = {} local function add(...) table.insert(log, table.concat({ ... }, " ")) end
local function show(v) return if type(v) == "buffer" then "buffer " .. buffer.tostring(v) else tostring(v) end
local mode = require("@lute/process").args[2]
local tls = if mode == "tls" then { certfilename = "tls/leaf.pem", keyfilename = "tls/leaf.key" } else nil
local r = net.server.serve({ port = 0, tls = tls, handler = function(q, s) if s:upgrade(q) then return nil end return { status = 201, body = q.path .. " " .. q.method .. " " .. q.body } end, websocket = {
	open = function(ws) add("server open") ws:send("welcome") end,
	message = function(ws, m) add("server message", show(m)) ws:send(m) if m == "bye" then ws:close(4000, "so long") end end,
	close = function(ws, c, m) add("server close", tostring(c), m) end } })
local base = `{if tls then "s" else ""}://localhost:{r.port}`
local ok, x = pcall(net.client.request, "http" .. base .. "/a?b=c", { method = "POST", body = "data" }) print(ok, if ok then x.status .. x.body else x)
local function client(name) return pcall(net.client.websocket, "ws" .. base .. "/" .. name, { onopen = function() add(name, "open") end, onmessage = function(m) add(name, "message", show(m)) end, onclose = function(c, m) add(name, "close", tostring(c), m) end, onerror = function(e) add(name, "error", e) end }) end
local function part(name) task.wait(0.2) print(name, "\n  " .. table.concat(log, "\n  ")) log = {} end
local ok, a = client("a") if not ok then print(a) end
if ok then a:send("one") a:send(buffer.fromstring("two")) part("messages") a:send("bye") part("server closes")
local _, b = client("b") task.wait(0.1) b:close() part("client closes")
local _, c = client("c") task.wait(0.1) add(tostring(r.close())) part("server ends") end
r.close() print("done")
