--!strict
-- `@lute/net/server`.
local net = require("@rust/lute").net
local task = require("@neoc/task")

export type ReceivedRequest = {
	method: string,
	path: string,
	body: string,
	query: { [string]: string },
	headers: { [string]: string },
}
export type ServerResponse = string | {
	status: number?,
	body: string?,
	headers: { [string]: string }?,
}
export type ServerWebSocket = {
	send: (self: ServerWebSocket, data: string | buffer) -> number,
	close: (self: ServerWebSocket, code: number?, message: string?) -> (),
}
export type WebSocketHandlers = {
	open: ((ws: ServerWebSocket) -> ())?,
	message: ((ws: ServerWebSocket, message: string | buffer) -> ())?,
	close: ((ws: ServerWebSocket, code: number, message: string) -> ())?,
	drain: ((ws: ServerWebSocket) -> ())?,
}
export type Server = {
	hostname: string,
	port: number,
	close: () -> boolean,
	upgrade: (self: Server, req: ReceivedRequest) -> boolean,
}
export type Handler = (request: ReceivedRequest, server: Server) -> ServerResponse?
export type Configuration = {
	hostname: string?,
	port: number?,
	reuseport: boolean?,
	tls: { certfilename: string, keyfilename: string, passphrase: string?, cafilename: string? }?,
	handler: Handler?,
	websocket: WebSocketHandlers?,
}

-- As in Lute, a number counts as its text.
local function text(value: unknown): string?
	return if type(value) == "string" or type(value) == "number" then tostring(value) else nil
end

local function decode(text: string): string
	local with_spaces = string.gsub(text, "+", " ")
	return (string.gsub(with_spaces, "%%(%x%x)", function(digits: string): string
		return string.char(tonumber(digits, 16) :: number)
	end))
end

-- As in Lute, only a pair with a `=` counts, the first one with a name does, and names stay as they are.
local function parse_query(query: string): { [string]: string }
	local values = {}
	for pair in string.gmatch(string.sub(query, 2), "[^&]+") do
		local name, value = string.match(pair, "^([^=]*)=(.*)$")
		if name and value and values[name] == nil then
			values[name] = decode(value)
		end
	end
	return values
end

local function received(texts: { string }, body: string): ReceivedRequest
	local headers = {}
	for place = 4, #texts, 2 do
		headers[texts[place]] = texts[place + 1]
	end
	return { method = texts[1], path = texts[2], query = parse_query(texts[3]), headers = headers, body = body }
end

local function respond(request: number, response: unknown)
	if type(response) == "string" or type(response) == "number" then
		net.server.respond(request, 200, { "Content-Type", "text/html" }, tostring(response))
		return
	elseif type(response) ~= "table" then
		net.server.respond(request, 500, {}, "Handler must return a string or a response table")
		return
	end
	local given = response :: { [string]: unknown }
	local headers = {}
	if type(given.headers) == "table" then
		for name, value in given.headers :: { [unknown]: unknown } do
			local name_as_text, value_as_text = text(name), text(value)
			if name_as_text and value_as_text then
				table.insert(headers, name_as_text)
				table.insert(headers, value_as_text)
			end
		end
	end
	local status = tonumber(given.status)
	net.server.respond(request, if status then status // 1 else 200, headers, text(given.body) or "")
end

local function answer(request: number, handler: Handler?, received_request: ReceivedRequest, server: Server)
	if handler == nil then
		if not net.server.upgrade(request) then
			net.server.respond(request, 404, {}, "No handler configured")
		end
		return
	end
	-- What cannot be sent, such as a status that is none, is the handler's mistake too.
	local is_done, problem = pcall(function()
		respond(request, handler(received_request, server))
	end)
	if not is_done then
		net.server.respond(request, 500, {}, `Server error: {problem}`)
	end
end

local function new_socket(id: number): ServerWebSocket
	return table.freeze({
		send = function(_: ServerWebSocket, data: string | buffer): number
			if type(data) == "buffer" then
				return net.socket.send(id, buffer.tostring(data), false)
			end
			return net.socket.send(id, data, true)
		end,
		close = function(_: ServerWebSocket, code: number?, message: string?)
			local given_code = if code == nil then 1000 else code
			if given_code < 0 or given_code > 65535 then
				error(`invalid websocket close code {given_code}`, 2)
			end
			net.socket.close(id, given_code, message or "")
		end,
	})
end

local function read_encryption(tls: unknown): ({ string }, string?)
	if type(tls) ~= "table" then
		return {}, nil
	end
	local given = tls :: { [string]: unknown }
	local certificate, key = text(given.certfilename), text(given.keyfilename)
	if certificate == nil then
		error("tls config requires 'certfilename' (string)", 0)
	elseif key == nil then
		error("tls config requires 'keyfilename' (string)", 0)
	end
	local files = { certificate, key }
	-- There may be none, and then this adds nothing.
	files[3] = text(given.passphrase) :: any
	return files, text(given.cafilename)
end

local function serve(config: Handler | Configuration): Server
	local given: { [string]: unknown }
	if type(config) == "function" then
		given = { handler = config }
	elseif type(config) == "table" then
		given = config :: any
	else
		error("serve requires a handler function or config table", 0)
	end
	local handler = if type(given.handler) == "function" then given.handler :: Handler else nil
	local has_sockets = type(given.websocket) == "table"
	local callbacks: WebSocketHandlers = if has_sockets then table.clone(given.websocket :: any) else {}
	if handler == nil and not has_sockets then
		error("config table requires a handler function, websocket config, or both", 0)
	end
	local files, authority = read_encryption(given.tls)
	local hostname = text(given.hostname) or "127.0.0.1"
	local id, port =
		net.server.serve(hostname, tonumber(given.port) or 3000, given.reuseport == true, has_sockets, files, authority)

	-- The numbers of the requests that the handler has not answered yet.
	local requests: { [ReceivedRequest]: number } = setmetatable({}, { __mode = "k" }) :: any
	local sockets: { [number]: ServerWebSocket } = {}
	local server: Server = {
		hostname = hostname,
		port = port,
		close = function(): boolean
			return net.server.close(id)
		end,
		upgrade = function(_: Server, request: ReceivedRequest): boolean
			local number = requests[request]
			return number ~= nil and net.server.upgrade(number)
		end,
	}

	-- Each in a coroutine of its own, so that one that waits does not hold up the others.
	local function call(callback: ((...any) -> ())?, ...: any)
		if type(callback) == "function" then
			task.spawn(callback, ...)
		end
	end
	task.defer(function()
		while true do
			local kind, about, texts, body, code = net.server.next_event(id)
			if kind == "request" then
				local request = received(texts, body)
				requests[request] = about
				task.spawn(answer, about, handler, request, server)
			elseif kind == "open" then
				sockets[about] = new_socket(about)
				call(callbacks.open, sockets[about])
			elseif kind == "text" then
				call(callbacks.message, sockets[about], body)
			elseif kind == "bytes" then
				call(callbacks.message, sockets[about], buffer.fromstring(body))
			elseif kind == "drain" then
				call(callbacks.drain, sockets[about])
			elseif kind == "close" then
				local socket = sockets[about]
				sockets[about] = nil
				call(callbacks.close, socket, code, body)
			elseif kind == "end" then
				break
			end
		end
	end)
	return server
end

return table.freeze({ serve = serve })
