local net = require("@lute/net")
local task = require("@lute/task")
local process = require("@lute/process")
local function q(s) return string.format("%q", s) end
local function dump(t) local o = {} for k, v in t do table.insert(o, `{q(k)}={q(tostring(v))}`) end table.sort(o) return table.concat(o, ",") end
local answers = {
	["/string"] = function() return "text" end, ["/empty"] = function() return "" end, ["/zero"] = function() return "a\0b" end,
	["/number"] = function() return 5 end, ["/nil"] = function() return nil end, ["/none"] = function() end, ["/true"] = function() return true end,
	["/table"] = function() return {} end, ["/body"] = function() return { body = "b\0c" } end, ["/bodynumber"] = function() return { body = 5.5 } end,
	["/bodytable"] = function() return { body = {} } end, ["/bodyfalse"] = function() return { body = false } end,
	["/status201"] = function() return { status = 201, body = "x" } end, ["/status204"] = function() return { status = 204 } end, ["/status204body"] = function() return { status = 204, body = "x" } end,
	["/status304"] = function() return { status = 304 } end, ["/status100"] = function() return { status = 100, body = "x" } end,
	["/status418"] = function() return { status = 418, body = "x" } end, ["/statustext"] = function() return { status = "404" } end, ["/statusword"] = function() return { status = "word" } end,
	["/status0"] = function() return { status = 0 } end, ["/statusminus"] = function() return { status = -1 } end, ["/statusfraction"] = function() return { status = 200.9 } end, ["/statushuge"] = function() return { status = 99999 } end,
	["/headers"] = function() return { headers = { ["X-One"] = "a", x = 5 } } end,
	["/headernumber"] = function() return { headers = { [5] = "a" } } end, ["/headerempty"] = function() return { headers = { ["X-E"] = "" } } end,
	["/headerbad"] = function() return { headers = { ["X y"] = "ä\1" } } end, ["/headerline"] = function() return { headers = { X = "a\r\nY: b" } } end, ["/headertable"] = function() return { headers = { X = {} } } end,
	["/length"] = function() return { headers = { ["Content-Length"] = "2" }, body = "abcd" } end, ["/type"] = function() return { headers = { ["Content-Type"] = "a/b" }, body = "abcd" } end,
	["/error"] = function() error("oh") end, ["/error0"] = function() error("oh", 0) end, ["/errortable"] = function() error({}) end, ["/errornil"] = function() error(nil) end, ["/errornumber"] = function() error(5) end,
	["/two"] = function() return "one", "two" end, ["/twotable"] = function() return "one", { status = 404 } end,
	["/yield"] = function() task.wait(0.02) return "later" end, ["/yielderror"] = function() task.wait(0.02) error("late", 0) end, ["/yieldnil"] = function() task.wait(0.02) return nil end, ["/yieldtable"] = function() task.wait(0.02) return { status = 404, body = "l" } end,
	["/yielderrortable"] = function() task.wait(0.02) error({}) end,
	["/upgrade"] = function(r, s) return tostring(s:upgrade(r)) end,
	["/server"] = function(r, s) local k = {} for n, v in s do table.insert(k, `{n}:{type(v)}`) end table.sort(k) return `{table.concat(k, " ")} {type(s.port)} {s.hostname} {type(s.close)} {getmetatable(s) ~= nil} {table.isfrozen(s)} {getmetatable(r) ~= nil} {table.isfrozen(r)}` end,
	["/large"] = function() return string.rep("x", 100000) end,
	["/stop"] = function() process.exit(0) return "" end,
}
local s = net.server.serve({ port = tonumber(process.args[2]) or 0, handler = function(r, server)
	local a = answers[r.path] if a then return a(r, server) end
	return { body = `{q(r.method)} {q(r.path)} [{dump(r.query)}] [{dump(r.headers)}] {q(r.body)}` }
end })
print(s.port)
