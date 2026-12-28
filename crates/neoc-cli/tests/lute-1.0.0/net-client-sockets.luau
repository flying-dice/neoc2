-- What `@lute/net/client.websocket` makes of the answers in `net-client-sockets-answers.txt`, and of odd calls. `lute_net.rs` answers, says at which
-- port, and compares the output, and the handshakes that it gets, with those of Lute 1.0.0.
local fs = require("@std/fs")
local net = require("@lute/net")
local process = require("@lute/process")
local task = require("@lute/task")

local port = process.args[2]
local base = "ws://127.0.0.1:" .. port

local function quoted(value: any): string
	local text = string.gsub(string.gsub(tostring(value), port, "PORT"), "0x%x+", "ADDRESS")
	if #text > 200 then
		text = string.sub(text, 1, 20) .. `...{#text}`
	end
	return (string.gsub(string.format("%q", text), "\\\n", "\\n"))
end

local function show(value: any): string
	return if type(value) == "buffer" then "buffer " .. quoted(buffer.tostring(value)) else `{typeof(value)} {quoted(value)}`
end

local jobs: { string } = {}
local running = 0
local function job(name: string, url: string, headers: any, after: ((any, (string) -> ()) -> ())?)
	table.insert(jobs, "")
	local place = #jobs
	running += 1
	task.spawn(function()
		local events = {}
		local function add(event: string)
			table.insert(events, event)
		end
		local function told(kind: string)
			return function(...: any)
				local values = table.pack(...)
				for index = 1, values.n do
					values[index] = show(values[index])
				end
				add(`{kind} {values.n} {table.concat(values, " ")}`)
			end
		end
		local options = { headers = headers, onopen = told("open"), onmessage = told("message"), onclose = told("close"), onerror = told("error") }
		local results = table.pack(pcall(net.client.websocket, url, options))
		local ok, socket = results[1], results[2]
		add(`returned {results.n} {ok} {if ok then typeof(socket) else quoted(socket)}`)
		if ok then
			if after then
				after(socket, add)
			end
			task.wait(0.5)
			add("send later " .. quoted(select(2, pcall(socket.send, socket, "late"))))
			add("close later " .. tostring(pcall(socket.close, socket)))
			task.wait(0.05)
		end
		jobs[place] = `{name} => {table.concat(events, " | ")}`
		running -= 1
	end)
end

for _, line in string.split(fs.readFileToString("net-client-sockets-answers.txt"), "\n") do
	local path = string.match(line, "^(/%S+) => ")
	if path then
		job(path, base .. path)
	end
end

local quiet = base .. "/quiet?"
local function send(...: any)
	local payloads = table.pack(...)
	return function(socket, add)
		for place = 1, payloads.n do
			local results = table.pack(pcall(socket.send, socket, payloads[place]))
			add(`sent {results.n} {results[1]} {quoted(results[2])}`)
		end
	end
end
job("send", quiet .. "1", nil, send("hello", "", "a\0b", buffer.fromstring("bin"), buffer.create(0), 5, true, nil, {}))
job("send much", quiet .. "2", nil, send(string.rep("x", 200), string.rep("y", 70000), string.rep("z", 500000)))
job("odd calls", quiet .. "3", nil, function(socket, add)
	local CALLS = {
		function()
			return socket:send()
		end,
		function()
			return socket:send("a", "b")
		end,
		function()
			return socket.send("a", "b")
		end,
		function()
			return socket.send(newproxy(), "b")
		end,
		function()
			return socket.close()
		end,
		function()
			return socket.close(1)
		end,
		function()
			return socket.close(newproxy())
		end,
		function()
			return socket:close(1, 2)
		end,
	}
	for _, call in CALLS do
		add(quoted(select(2, pcall(call))))
	end
end)
job("what it is", quiet .. "4", nil, function(socket, add)
	add(`{typeof(socket)} {type(socket)} {quoted(socket)} {tostring(getmetatable(socket) ~= nil)}`)
	for _, name in { "send", "close", "x", "readyState", 1 } do
		add(`{name} {type(socket[name])}`)
	end
	add(quoted(select(2, pcall(function()
		socket.x = 1
	end))))
	add(quoted(select(2, pcall(function()
		return #socket
	end))))
end)
job("close", quiet .. "5", nil, function(socket, add)
	add(`closed {select("#", pcall(socket.close, socket))}`)
	add(quoted(select(2, pcall(socket.send, socket, "x"))))
	add(tostring(pcall(socket.close, socket)))
end)
job("send and close", quiet .. "6", nil, function(socket)
	socket:send("one")
	socket:close()
end)

local HEADERS: { any } = {
	{ X = "y" }, { Host = "h" }, { ["Sec-WebSocket-Protocol"] = "zz" }, { N = 5 }, { T = {} }, { Upgrade = "no" }, { ["Sec-WebSocket-Version"] = "8" },
	{ ["Sec-WebSocket-Key"] = "abc" }, { Connection = "x" }, { Accept = "x" }, { Authorization = "x" }, { ["User-Agent"] = "x" }, { X = "" },
	{ Host = "" }, { Upgrade = "" }, { Accept = " " }, { Connection = "" }, { ["Transfer-Encoding"] = "chunked" },
}
for place, headers in HEADERS do
	job(`headers {place}`, `{quiet}headers{place}`, headers)
end

local URLS = {
	`ws://u:p@127.0.0.1:{port}/quiet?user`, `ws://127.0.0.1:{port}?quiet`, `WS://127.0.0.1:{port}/quiet?upper#x`, `ws://127.1:{port}/quiet?short`,
	`ws://127.0.0.1:{port}/a/../quiet?dots`, `ws://127.0.0.1:{port}/quiet?ä`, "", "ws://", "ws://127.0.0.1:1/", "ws://a b/", "ftp://127.0.0.1:1/",
	"foo://x", "ws://127.0.0.1:x/",
}
for _, url in URLS do
	job(`url {quoted(url)}`, url)
end

while running > 0 do
	task.wait(0.05)
end
print(table.concat(jobs, "\n"))
local websocket: any = net.client.websocket
print("without address =>", pcall(websocket))
print("table as address =>", pcall(websocket, {}))
print("no functions =>", typeof(websocket(base .. "/text", { onopen = 5, onmessage = "x" })))
