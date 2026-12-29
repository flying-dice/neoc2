--!strict
--!optimize 1
-- `@lute/net/server`.
local server = require("@rust/lute").net_server
local handles = require("@neoc/handles")
local requests = require("@neoc/requests")
local task = require("@neoc/task")
local arguments = require("@internal/arguments")
local network = require("@internal/network")

local is_text, refuse_type = arguments.is_text, arguments.refuse_type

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

local STATUS_TEXTS = table.freeze({
	[200] = "200 OK",
	[201] = "201 Created",
	[204] = "204 No Content",
	[400] = "400 Bad Request",
	[401] = "401 Unauthorized",
	[403] = "403 Forbidden",
	[404] = "404 Not Found",
	[500] = "500 Internal Server Error",
})

-- The number that the crate has for each.
local numbers: { [ServerWebSocket]: number } = setmetatable({}, { __mode = "k" }) :: any

-- As in Lute, a closed one takes anything.
local function send(...: any): number
	network.check_payload_count(select("#", ...))
	local socket, payload = ...
	network.check_handle(socket, "ServerWebSocketHandle.send", 2)
	local number = numbers[socket]
	if not number or server.is_socket_closed(number) then
		return 0
	end
	local content, is_content_text = network.check_payload(payload, "ServerWebSocketHandle.send")
	return server.send(number, content, is_content_text)
end

local function check_code(value: unknown): number
	local code = tonumber(value)
	if not code then
		refuse_type(value, 2, "ServerWebSocketHandle.close", "number")
	end
	return network.to_int(code :: number)
end

local function check_reason(value: unknown): string
	if not is_text(value) then
		refuse_type(value, 3, "ServerWebSocketHandle.close", "string")
	end
	return tostring(value)
end

local function close(...: any)
	local socket, given_code, given_reason = ...
	network.check_handle(socket, "ServerWebSocketHandle.close", select("#", ...))
	local number = numbers[socket]
	if not number or server.is_socket_closed(number) then
		return
	end
	local code = if given_code == nil then 1000 else check_code(given_code)
	if code < 0 or code > 65535 then
		error(`invalid websocket close code {code}`, 2)
	end
	local reason = if given_reason == nil then "" else check_reason(given_reason)
	server.close_socket(number, code, reason)
end

local methods = { send = send, close = close }
local socket_metatable = {
	__index = function(_, name)
		return methods[name]
	end,
	__type = "ServerWebSocketHandle",
}

-- What Lute takes as a text of C ends there.
local function until_zero(text: string): string
	return string.match(text, "^%Z*") :: string
end

-- The status, the headers and the body for what a handler has returned. A metatable of it can raise an error.
local function answer_of(response: any): (string, { string }, string)
	if is_text(response) then
		return STATUS_TEXTS[200], { "Content-Type", "text/html" }, until_zero(tostring(response))
	end
	if type(response) ~= "table" then
		return STATUS_TEXTS[500], {}, "Handler must return a string or a response table"
	end
	local given_status = tonumber(response.status)
	local status = if given_status then network.to_int(given_status) else 200
	-- Lute crashes on a header whose name is a number.
	local headers = network.flat_headers(response.headers, true)
	local body = response.body
	return STATUS_TEXTS[status] or `{status} Status`, headers, if is_text(body) then tostring(body) else ""
end

local function answer_of_error(problem: unknown): (string, { string }, string)
	local text = if is_text(problem) then until_zero(tostring(problem)) else "Server error"
	return STATUS_TEXTS[500], {}, "Server error: " .. text
end

-- For `server:upgrade(request)` with the server that `serve` gives: what makes a WebSocket of each request.
local upgrades: { [ReceivedRequest]: () -> boolean } = setmetatable({}, { __mode = "k" }) :: any

local function check_tables(first: unknown, second: unknown, count: number)
	for place = 1, 2 do
		local value = if place == 1 then first else second
		if place > count then
			error(`missing argument #{place} to 'server_upgrade' (table expected)`, 3)
		elseif type(value) ~= "table" then
			refuse_type(value, place, "server_upgrade", "table")
		end
	end
end

local function upgrade(...: any): boolean
	local base, request = ...
	check_tables(base, request, select("#", ...))
	local upgrade_this = upgrades[request]
	return if upgrade_this then upgrade_this() else false
end

local function handle(connection: number, can_upgrade: boolean, handler: Handler?, base: Server)
	if not handler then
		if not can_upgrade then
			server.respond(connection, STATUS_TEXTS[404], {}, "No handler configured")
		else
			server.upgrade(connection)
		end
		return
	end

	local method, path, body, headers, query = server.request(connection)
	local request: ReceivedRequest = {
		method = method,
		path = path,
		query = network.named_headers(query),
		headers = network.named_headers(headers),
		body = body,
	}
	setmetatable(request :: any, {})
	-- The connection can have another request after this one.
	local is_over, is_upgraded = false, false
	local function upgrade_this(): boolean
		is_upgraded = is_upgraded or not is_over and server.upgrade(connection)
		-- Only the first time.
		local is_first = is_upgraded and not is_over
		is_over = is_over or is_upgraded
		return is_first
	end
	upgrades[request] = upgrade_this
	local server_of_request: Server = setmetatable({ upgrade = upgrade_this }, { __index = base }) :: any

	local function finish(ok: boolean, ...: any)
		if is_over then
			return
		end
		local problem: any = ...
		local status, headers, body = "", {}, ""
		if ok then
			local count = select("#", ...)
			local response = if count > 0 then (select(count, ...)) else nil
			ok, status, headers, body = pcall(answer_of, response)
			problem = status
		end
		-- What reads the response can wait too.
		if is_over then
			return
		end
		if not ok then
			status, headers, body = answer_of_error(problem)
		end
		server.respond(connection, status, headers, body)
		-- Not before: a request can be stopped at any call, and is answered below if it was not here.
		is_over = true
	end
	local coroutine_of_handler = requests.spawn(function()
		finish(pcall(handler, request, server_of_request))
	end, function(reason)
		if not is_over then
			is_over = true
			server.respond(connection, answer_of_error(reason))
		end
	end, server.waited(connection))
	local has_ended = coroutine.status(coroutine_of_handler) == "dead"
	if has_ended and is_over then
		return
	end
	-- One that has ended without an answer was stopped, and gets that later.
	if can_upgrade and not has_ended then
		coroutine.close(coroutine_of_handler)
		if not is_over then
			is_over = true
			server.respond(connection, STATUS_TEXTS[500], {}, "upgrade handler cannot yield")
		end
	else
		server.answer_later(connection)
	end
end

local function if_function(value: any): (...any) -> ()
	return if type(value) == "function" then value else function() end
end

-- Until the server is closed, this keeps the program running. Each callback gets a coroutine of its own, so none holds up the others.
local function run(number: number, base: Server, handler: Handler?, callbacks: { [string]: (...any) -> () })
	local sockets: { [number]: ServerWebSocket } = {}
	while true do
		local kind, connection, content, code = server.next_event(number)
		local socket = sockets[connection]
		if kind == "end" then
			return
		elseif kind == "request" or kind == "upgrade" then
			handle(connection, kind == "upgrade", handler, base)
		elseif kind == "open" then
			socket = handles.new(socket_metatable) :: any
			numbers[socket], sockets[connection] = connection, socket
			task.defer(callbacks.open, socket)
		elseif kind == "text" then
			task.defer(callbacks.message, socket, content)
		elseif kind == "bytes" then
			task.defer(callbacks.message, socket, buffer.fromstring(content))
		elseif kind == "drain" then
			task.defer(callbacks.drain, socket)
		elseif kind == "close" then
			sockets[connection] = nil
			task.defer(callbacks.close, socket, code, content)
		end
	end
end

local function encryption(tls: any): { string }
	if type(tls) ~= "table" then
		return {}
	end
	local files = {}
	for _, name in { "certfilename", "keyfilename" } do
		if not is_text(tls[name]) then
			error(`tls config requires '{name}' (string)`, 3)
		end
		table.insert(files, tostring(tls[name]))
	end
	for _, name in { "passphrase", "cafilename" } do
		table.insert(files, if is_text(tls[name]) then tostring(tls[name]) else "")
	end
	return files
end

local function serve(config: Handler | Configuration): Server
	local options: any = if type(config) == "table" then config else { handler = config }
	local hostname = if is_text(options.hostname) then until_zero(tostring(options.hostname)) else "127.0.0.1"
	local port = network.to_int(tonumber(options.port) or 3000)
	local shares_port = options.reuseport == true
	local files = encryption(options.tls)
	local handler: Handler? = if type(options.handler) == "function" then options.handler else nil
	local handlers: any = if type(options.websocket) == "table" then options.websocket else nil
	if not handler and not handlers then
		error(
			if type(config) == "table"
				then "config table requires a handler function, websocket config, or both"
				else "serve requires a handler function or config table",
			2
		)
	end
	local callbacks = {}
	for _, name in { "open", "message", "close", "drain" } do
		callbacks[name] = if_function(handlers and handlers[name])
	end

	local is_listening, number, used_port = false, 0, 0
	if port >= 0 then
		is_listening, number, used_port = pcall(server.listen, hostname, port % 65536, shares_port, handlers ~= nil, files)
	end
	if not is_listening then
		error(`failed to listen on port {port}, is it already in use? consider the reuseport option`, 2)
	end
	local base: Server = {
		hostname = hostname,
		port = used_port,
		close = function()
			return server.close(number)
		end,
		upgrade = upgrade,
	}
	task.spawn(run, number, base, handler, callbacks)
	return base
end

return table.freeze({ serve = serve })
