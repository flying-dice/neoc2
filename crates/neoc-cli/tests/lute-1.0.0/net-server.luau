-- A server that answers each path in another way. `lute_net.rs` sends it what `net-server-requests.txt` has, and compares the answers with those of
-- Lute 1.0.0.
local net = require("@lute/net")
local process = require("@lute/process")
local task = require("@lute/task")

local function quoted(value: any): string
	return string.format("%q", tostring(value))
end

local function show(values: { [string]: string }): string
	local shown = {}
	for name, value in values do
		table.insert(shown, `{quoted(name)}={quoted(value)}`)
	end
	table.sort(shown)
	return table.concat(shown, ",")
end

local function always(...: any)
	local results = table.pack(...)
	return function()
		return table.unpack(results, 1, results.n)
	end
end

local function later(answer: () -> any)
	return function()
		task.wait(0.02)
		return answer()
	end
end

local function fail(problem: any)
	return function()
		error(problem, 0)
	end
end

local ANSWERS: { [string]: (...any) -> any } = {
	["/string"] = always("text"),
	["/empty"] = always(""),
	["/zero"] = always("a\0b"),
	["/number"] = always(5),
	["/nil"] = always(nil),
	["/none"] = always(),
	["/true"] = always(true),
	["/table"] = always({}),
	["/body"] = always({ body = "b\0c" }),
	["/bodynumber"] = always({ body = 5.5 }),
	["/bodytable"] = always({ body = {} }),
	["/bodyfalse"] = always({ body = false }),
	["/status201"] = always({ status = 201, body = "x" }),
	["/status204"] = always({ status = 204 }),
	["/status204body"] = always({ status = 204, body = "x" }),
	["/status304"] = always({ status = 304 }),
	["/status100"] = always({ status = 100, body = "x" }),
	["/status418"] = always({ status = 418, body = "x" }),
	["/statustext"] = always({ status = "404" }),
	["/statusword"] = always({ status = "word" }),
	["/status0"] = always({ status = 0 }),
	["/statusminus"] = always({ status = -1 }),
	["/statusfraction"] = always({ status = 200.9 }),
	["/statushuge"] = always({ status = 99999 }),
	["/headers"] = always({ headers = { ["X-One"] = "a", x = 5 } }),
	["/headerempty"] = always({ headers = { ["X-E"] = "" } }),
	["/headerbad"] = always({ headers = { ["X y"] = "ä\1" } }),
	["/headerline"] = always({ headers = { X = "a\r\nY: b" } }),
	["/headertable"] = always({ headers = { X = {} } }),
	["/length"] = always({ headers = { ["Content-Length"] = "2" }, body = "abcd" }),
	["/type"] = always({ headers = { ["Content-Type"] = "a/b" }, body = "abcd" }),
	["/error"] = function()
		error("oh")
	end,
	["/error0"] = fail("oh"),
	["/errortable"] = fail({}),
	["/errornil"] = fail(nil),
	["/errornumber"] = fail(5),
	["/two"] = always("one", "two"),
	["/twotable"] = always("one", { status = 404 }),
	["/yield"] = later(always("later")),
	["/yielderror"] = later(fail("late")),
	["/yieldnil"] = later(always(nil)),
	["/yieldtable"] = later(always({ status = 404, body = "l" })),
	["/yielderrortable"] = later(fail({})),
	["/upgrade"] = function(request, server)
		return tostring(server:upgrade(request))
	end,
	["/server"] = function(request, server)
		local kinds = {}
		for name, value in server do
			table.insert(kinds, `{name}:{type(value)}`)
		end
		local shown = `{table.concat(kinds, " ")} {type(server.port)} {server.hostname} {type(server.close)}`
		local tables = `{getmetatable(server) ~= nil} {table.isfrozen(server)} {getmetatable(request) ~= nil} {table.isfrozen(request)}`
		return `{shown} {tables}`
	end,
	["/large"] = always(string.rep("x", 100000)),
}

net.server.serve({
	port = tonumber(process.args[2]),
	handler = function(request, server)
		local answer = ANSWERS[request.path]
		if answer then
			return answer(request, server)
		end
		local place = `{quoted(request.method)} {quoted(request.path)}`
		return { body = `{place} [{show(request.query)}] [{show(request.headers)}] {quoted(request.body)}` }
	end,
})
