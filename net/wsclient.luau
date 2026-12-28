local net = require("@lute/net")
local task = require("@lute/task")
local base = "ws://127.0.0.1:18302"
local function q(s) if type(s) == "string" and #s > 200 then s = string.sub(s, 1, 20) .. `...{#s}` end return (string.gsub(string.format("%q", tostring(s)), "\\\n", "\\n")) end
local function show(v) if type(v) == "buffer" then return "buffer " .. q(buffer.tostring(v)) end return `{typeof(v)} {q(v)}` end
local function run(name, url, options, after)
	local lines = {}
	local function add(s) table.insert(lines, s) end
	options = options or {}
	options.onopen = function(...) add(`open {select("#", ...)}`) end
	options.onmessage = function(...) local t = table.pack(...) add(`message {t.n} {show(t[1])}`) end
	options.onclose = function(...) local t = table.pack(...) add(`close {t.n} {show(t[1])} {show(t[2])}`) end
	options.onerror = function(...) local t = table.pack(...) add(`error {t.n} {show(t[1])}`) end
	local r = table.pack(pcall(net.client.websocket, url, options))
	add(`returned {r.n} {r[1]} {typeof(r[2])} {if r[1] then "" else q(r[2])}`)
	if r[1] and after then after(r[2], add) end
	task.wait(0.25)
	if r[1] then add("send later " .. q(select(2, pcall(r[2].send, r[2], "late")))) add("close later " .. tostring(pcall(r[2].close, r[2]))) task.wait(0.02) end
	return name .. " => " .. table.concat(lines, " | ")
end
local jobs, done = {}, 0
local function job(...) local a, i = table.pack(...), #jobs + 1 jobs[i] = "" task.spawn(function() jobs[i] = run(table.unpack(a, 1, a.n)) done += 1 end) end
job("/text", base .. "/text")
job("/binary", base .. "/binary")
job("/empty", base .. "/empty")
job("/nul", base .. "/nul")
job("/bad8", base .. "/bad8")
job("/frag", base .. "/frag")
job("/fragbin", base .. "/fragbin")
job("/fragwait", base .. "/fragwait")
job("/fragping", base .. "/fragping")
job("/fragempty", base .. "/fragempty")
job("/fragtext", base .. "/fragtext")
job("/fragmixed", base .. "/fragmixed")
job("/cont", base .. "/cont")
job("/two", base .. "/two")
job("/split", base .. "/split")
job("/l125", base .. "/l125")
job("/l126", base .. "/l126")
job("/l70000", base .. "/l70000")
job("/l20000", base .. "/l20000")
job("/ping", base .. "/ping")
job("/ping0", base .. "/ping0")
job("/ping125", base .. "/ping125")
job("/ping126", base .. "/ping126")
job("/pong", base .. "/pong")
job("/close", base .. "/close")
job("/close1", base .. "/close1")
job("/closebye", base .. "/closebye")
job("/close3000", base .. "/close3000")
job("/close1005", base .. "/close1005")
job("/close0", base .. "/close0")
job("/close65535", base .. "/close65535")
job("/closelong", base .. "/closelong")
job("/closetoolong", base .. "/closetoolong")
job("/drop", base .. "/drop")
job("/dropafter", base .. "/dropafter")
job("/dropfrag", base .. "/dropfrag")
job("/dropmid", base .. "/dropmid")
job("/reset", base .. "/reset")
job("/masked", base .. "/masked")
job("/rsv", base .. "/rsv")
job("/op3", base .. "/op3")
job("/op11", base .. "/op11")
job("/pingfrag", base .. "/pingfrag")
job("/afterclose", base .. "/afterclose")
job("/echo", base .. "/echo")
job("/with", base .. "/with")
job("/huge", base .. "/huge")
job("/h200", base .. "/h200")
job("/h404", base .. "/h404")
job("/h401", base .. "/h401")
job("/h302", base .. "/h302")
job("/hnone", base .. "/hnone")
job("/hbad", base .. "/hbad")
job("/noaccept", base .. "/noaccept")
job("/badaccept", base .. "/badaccept")
job("/noupgrade", base .. "/noupgrade")
job("/only101", base .. "/only101")
job("/protocol", base .. "/protocol")

local function send(...) local a = table.pack(...) return function(w, add) for i = 1, a.n do local r = table.pack(pcall(w.send, w, a[i])) add(`sent {r.n} {r[1]} {q(r[2])}`) end task.wait(0.1) end end
job("send text", base .. "/echo?1", nil, send("hello", "", "a\0b", buffer.fromstring("bin"), buffer.create(0), 5))
job("send wrong", base .. "/echo?2", nil, send(true, nil, {}))
job("send large", base .. "/echo?3", nil, send(string.rep("x", 200), string.rep("y", 70000), string.rep("z", 500000)))
job("send none", base .. "/echo?4", nil, function(w, add) for n, f in { function() return w:send() end, function() return w:send("a", "b") end, function() return w.send("a", "b") end, function() return w.send(newproxy(), "b") end, function() return w.close() end, function() return w.close(1) end, function() return w.close(newproxy()) end, function() return w:close(1, 2) end } do add(n .. q(select(2, pcall(f)))) end end)
job("handle", base .. "/echo?5", nil, function(w, add) add(typeof(w)) add(type(w)) add(string.gsub(tostring(w), "0x%x+", "P")) for _, k in { "send", "close", "x", "readyState" } do add(k .. type(select(2, pcall(function() return w[k] end)))) end add(tostring(getmetatable(w))) for _, f in { function() return w.x end, function() w.x = 1 end, function() return w[1] end, function() return #w end } do add(q(select(2, pcall(f)))) end add(debug.info(w.send, "n") .. " " .. debug.info(w.close, "n")) add(tostring(w.send == w.send)) end)
job("close", base .. "/echo?6", nil, function(w, add) add("closing") local r = table.pack(pcall(w.close, w)) add(`closed {r.n} {r[1]}`) add(q(select(2, pcall(w.send, w, "x")))) add(tostring(pcall(w.close, w))) end)
job("send then close", base .. "/echo?7", nil, function(w, add) w:send("one") w:send("two") w:close() end)
job("headers", base .. "/echo?8", { headers = { X = "y", Host = "h", ["Sec-WebSocket-Protocol"] = "zz", N = 5, T = {} } })
job("headers upgrade", base .. "/echo?9", { headers = { Upgrade = "no", ["Sec-WebSocket-Version"] = "8", ["Sec-WebSocket-Key"] = "abc" } })
job("user", "ws://u:p@127.0.0.1:18302/echo?10") job("path", "ws://127.0.0.1:18302?11") job("http", "http://127.0.0.1:18302/echo?12") job("no scheme", "127.0.0.1:18302/echo?13") job("upper", "WS://127.0.0.1:18302/echo?14#x")
for _, u in { "", "ws://", "ws://127.0.0.1:1/", "wss://127.0.0.1:18302/echo?15", "ws://no-such-host.invalid/", "ws://a b/", "ftp://127.0.0.1:1/", "file:///etc/hostname", "foo://x", "ws://127.0.0.1:x/" } do job("url " .. q(u), u) end
while done < #jobs do task.wait(0.05) end
print(table.concat(jobs, "\n"))
local w = net.client.websocket
for n, f in { function() return w() end, function() return w({}) end, function() return typeof(w(base .. "/text")) end, function() return typeof(w(base .. "/text", 5)) end, function() return typeof(w(base .. "/text", { onopen = 5, onmessage = "x" })) end } do print(n, pcall(f)) end
