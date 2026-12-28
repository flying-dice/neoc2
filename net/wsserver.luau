local net = require("@lute/net")
local task = require("@lute/task")
local process = require("@lute/process")
local fs = require("@std/fs")
local out = process.args[3]
local lines = {}
local function q(s) if type(s) == "string" and #s > 150 then s = string.sub(s, 1, 12) .. `...{#s}` end return (string.gsub(string.format("%q", tostring(s)), "\\\n", "\\n")) end
local function show(v) if type(v) == "buffer" then return "buffer " .. q(buffer.tostring(v)) end return `{typeof(v)} {q(v)}` end
local function add(s) table.insert(lines, s) end
task.spawn(function() local n = 0 while true do task.wait(0.02) if #lines ~= n then n = #lines fs.writeStringToFile(out, table.concat(lines, "\n")) end end end)
local function try(n, f, ...) local r = table.pack(pcall(f, ...)) add(`  {n}: {r.n} {r[1]} {if r[1] then show(r[2]) else q(r[2])}`) end
local upgrades = {
	["/yes"] = function(r, s) add("  upgrade " .. show(s:upgrade(r))) end,
	["/after"] = function(r, s) s:upgrade(r) return "ignored" end,
	["/twice"] = function(r, s) add("  first " .. show(s:upgrade(r))) try("second", s.upgrade, s, r) end,
	["/no"] = function(r, s) end, ["/refuse"] = function(r, s) return { status = 403, body = "no" } end, ["/text"] = function() return "plain" end,
	["/error"] = function() error("oh", 0) end, ["/errorafter"] = function(r, s) s:upgrade(r) error("oh", 0) end, ["/errortable"] = function() error({}) end,
	["/yield"] = function(r, s) task.wait(0.01) return "x" end, ["/yieldafter"] = function(r, s) s:upgrade(r) task.wait(0.01) add("  after yield") end, ["/upgradelater"] = function(r, s) task.wait(0.01) try("later", s.upgrade, s, r) end,
	["/noargs"] = function(r, s) try("none", s.upgrade) try("server", s.upgrade, s) try("text", s.upgrade, s, "x") try("table", s.upgrade, s, {}) end,
	["/dot"] = function(r, s) try("dot", s.upgrade, r) end, ["/anytable"] = function(r, s) try("other", s.upgrade, {}, {}) end,
	["/options"] = function(r, s) try("options", s.upgrade, s, r, { headers = { ["X-A"] = "b" } }) end,
	["/spawn"] = function(r, s) task.spawn(function() try("spawned", s.upgrade, s, r) end) end,
}
local kept
local s = net.server.serve({
	port = tonumber(process.args[2]),
	handler = function(r, server)
		local h = {} for k, v in r.headers do table.insert(h, `{k}={v}`) end table.sort(h)
		add(`request {r.method} {r.path} {table.concat(h, ",")}`)
		local f = upgrades[r.path] or upgrades["/yes"]
		return f(r, server)
	end,
	websocket = {
		open = function(...) local ws = ... add(`open {select("#", ...)} {typeof(ws)} {type(ws)} {type(ws.send)} {type(ws.close)} {type(ws.x)} {tostring(getmetatable(ws) ~= nil)}`) kept = ws end,
		message = function(...)
			local ws, m = ...
			add(`message {select("#", ...)} {show(m)}`)
			local c = if type(m) == "string" then m else ""
			if c == "send" then
				for i, v in { "text", "", buffer.fromstring("b\0"), buffer.create(0), 5 } do try("send " .. i, ws.send, ws, v) end
				try("true", ws.send, ws, true) try("none", ws.send, ws) try("two", ws.send, ws, "a", "b") try("dot", ws.send, "a", "b") try("no", ws.send) try("bad8", ws.send, ws, "\xff")
			elseif c == "large" then for i = 1, 6 do try("large " .. i, ws.send, ws, string.rep("x", 1000000)) end
			elseif string.sub(c, 1, 5) == "close" then
				local a = { ["close"] = {}, ["close 1000"] = { 1000 }, ["close 4000"] = { 4000, "bye" }, ["close 1005"] = { 1005 }, ["close 999"] = { 999 }, ["close 5000"] = { 5000, "x" }, ["close 0"] = { 0 }, ["close word"] = { "x" }, ["close text"] = { "4001", "t" }, ["close table"] = { 1000, {} }, ["close fraction"] = { 4000.7 }, ["close long"] = { 1000, string.rep("r", 200) }, ["close big"] = { 2 ^ 40 }, ["close minus"] = { -1 }, ["close nil"] = { nil :: any, "why" } }
				for _, code in { 1001, 1002, 1003, 1004, 1006, 1007, 1011, 1012, 1014, 1015, 1016, 2999, 3000, 4999 } do a["close " .. code] = { code } end
				local args = a[c] or {}
				try(c, ws.close, ws, if c == "close nil" then nil else args[1], args[2])
				try("send after", ws.send, ws, "x") try("close after", ws.close, ws)
			elseif c == "bare" then try("bare", function() return ws:close() end) try("dot", ws.close) try("two", ws.close, 1, 2)
			elseif c == "error" then error("in message", 0)
			elseif c == "wait" then task.wait(0.05) add("  waited") try("send", ws.send, ws, "w")
			elseif c == "same" then add("  same " .. tostring(ws == kept) .. " " .. tostring(rawequal(ws, kept)))
			end
		end,
		close = function(...) local ws, code, why = ... add(`close {select("#", ...)} {typeof(ws)} {show(code)} {show(why)}`) try("send", ws.send, ws, "x") try("close", ws.close, ws) end,
		drain = function(...) add(`drain {select("#", ...)}`) end,
	},
})
