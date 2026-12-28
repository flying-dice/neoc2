-- A server that prints what happens to the WebSocket of one client, and ends after that. `lute_net.rs` starts it for each line of
-- `net-server-sockets-requests.txt`, sends that, and compares the answer and the output with those of Lute 1.0.0.
local net = require("@lute/net")
local process = require("@lute/process")
local task = require("@lute/task")

local function quoted(value: any): string
	local text = tostring(value)
	if #text > 150 then
		text = string.sub(text, 1, 12) .. `...{#text}`
	end
	return (string.gsub(string.format("%q", text), "\\\n", "\\n"))
end

local function show(value: any): string
	return if type(value) == "buffer" then "buffer " .. quoted(buffer.tostring(value)) else `{typeof(value)} {quoted(value)}`
end

local function try(name: string, action: (...any) -> any, ...: any)
	local results = table.pack(pcall(action, ...))
	print(`{name}: {results.n} {results[1]} {show(results[2])}`)
end

local HANDLERS: { [string]: (any, any) -> any } = {
	["/yes"] = function(request, server)
		print("upgrade", server:upgrade(request))
	end,
	["/after"] = function(request, server)
		server:upgrade(request)
		return "ignored"
	end,
	["/no"] = function() end,
	["/refuse"] = function()
		return { status = 403, body = "no" }
	end,
	["/text"] = function()
		return "plain"
	end,
	["/error"] = function()
		error("oh", 0)
	end,
	["/errorafter"] = function(request, server)
		server:upgrade(request)
		error("oh", 0)
	end,
	["/errortable"] = function()
		error({})
	end,
	["/yield"] = function()
		task.wait(0.01)
		return "x"
	end,
	["/yieldafter"] = function(request, server)
		server:upgrade(request)
		task.wait(0.01)
		print("after the wait")
	end,
	["/upgradelater"] = function(request, server)
		task.wait(0.01)
		try("later", server.upgrade, server, request)
	end,
	["/dot"] = function(request, server)
		try("dot", server.upgrade, request)
	end,
	["/anytable"] = function(_, server)
		try("other tables", server.upgrade, {}, {})
	end,
	["/options"] = function(request, server)
		try("options", server.upgrade, server, request, { headers = { ["X-A"] = "b" } })
	end,
	["/spawn"] = function(request, server)
		task.spawn(function()
			try("spawned", server.upgrade, server, request)
		end)
	end,
}

-- For a message `close X`.
local CLOSE: { [string]: { any } } = {
	["close"] = {},
	["close bye"] = { 4000, "bye" },
	["close reason"] = { 5000, "x" },
	["close word"] = { "x" },
	["close text"] = { "4001", "t" },
	["close table"] = { 1000, {} },
	["close fraction"] = { 4000.7 },
	["close long"] = { 1000, string.rep("r", 200) },
	["close big"] = { 2 ^ 40 },
	["close minus"] = { -1 },
}

local MESSAGES: { [string]: (any) -> () } = {
	send = function(socket)
		for place, payload: any in { "text", "", buffer.fromstring("b\0"), buffer.create(0), 5, true, "\xff" } do
			try(`send {place}`, socket.send, socket, payload)
		end
		try("nothing", socket.send, socket)
		try("two", socket.send, socket, "a", "b")
		try("dot", socket.send, "a", "b")
		try("no arguments", socket.send)
	end,
	bare = function(socket)
		try("bare", function()
			return socket:close()
		end)
		try("dot", socket.close)
		try("two", socket.close, 1, 2)
	end,
	error = function()
		error("in message", 0)
	end,
	wait = function(socket)
		task.wait(0.05)
		try("send after the wait", socket.send, socket, "w")
	end,
}

local server
local is_open = false
local opened: any
server = net.server.serve({
	port = tonumber(process.args[2]),
	handler = function(request, given)
		local headers = {}
		for name, value in request.headers do
			table.insert(headers, `{name}={value}`)
		end
		table.sort(headers)
		print(`request {request.method} {request.path} {table.concat(headers, ",")}`)
		task.delay(0.4, function()
			if not is_open then
				server.close()
			end
		end)
		return (HANDLERS[request.path] or HANDLERS["/yes"])(request, given)
	end,
	websocket = {
		open = function(...)
			local socket: any = ...
			is_open, opened = true, socket
			local fields = `{type(socket.send)} {type(socket.close)} {type(socket.x)} {getmetatable(socket) ~= nil}`
			print(`open {select("#", ...)} {typeof(socket)} {type(socket)} {fields}`)
		end,
		message = function(...)
			local socket: any, payload = ...
			print(`message {select("#", ...)} {show(payload)} {rawequal(socket, opened)}`)
			local action = MESSAGES[payload :: any]
			local code = string.match(tostring(payload), "^close (%d+)$")
			local arguments = CLOSE[payload :: any] or if code then { tonumber(code) } else nil
			if action then
				action(socket)
			elseif arguments then
				try("close", socket.close, socket, table.unpack(arguments))
				try("send after", socket.send, socket, "x")
				try("close after", socket.close, socket)
			end
		end,
		close = function(...)
			local socket: any, code, reason = ...
			print(`close {select("#", ...)} {typeof(socket)} {show(code)} {show(reason)}`)
			try("send", socket.send, socket, "x")
			try("close", socket.close, socket)
			task.delay(0.1, server.close)
		end,
		drain = function(...)
			print(`drain {select("#", ...)}`)
		end,
	},
})
