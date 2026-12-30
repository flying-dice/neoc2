--!strict
--!optimize 1
-- `@lute/net/server` for apps. The functions behind it are in `src/serving.rs`: NeoCloud has the port and the encryption, and nothing becomes a WebSocket.
-- What a script passes for these is checked as in Lute, and changes nothing.
local server = require("@rust/lute").net_server
local requests = require("@neoc/requests")
local task = require("@neoc/task")
local arguments = require("@internal/arguments")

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
	websocket: { [string]: (...any) -> () }?,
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

local INT_MIN, INT_MAX = -2 ^ 31, 2 ^ 31 - 1

-- As a number that C++ puts in an `int`. It does not define what one without room becomes. In Lute on x86-64 it is the smallest.
local function to_int(value: number): number
	local whole = if value < 0 then math.ceil(value) else math.floor(value)
	return if whole >= INT_MIN and whole <= INT_MAX then whole else INT_MIN
end

-- What Lute takes as a text of C ends there.
local function until_zero(text: string): string
	return string.match(text, "^%Z*") :: string
end

-- Each name with its value behind it. As in Lute, anything else than texts and numbers is left out.
local function flat_headers(headers: unknown): { string }
	local flat = {}
	if type(headers) ~= "table" then
		return flat
	end
	for name, value in next, headers :: { [unknown]: unknown } do
		if is_text(name) and is_text(value) then
			table.insert(flat, tostring(name))
			table.insert(flat, tostring(value))
		end
	end
	return flat
end

-- The other way around.
local function named_headers(flat: { string }): { [string]: string }
	local headers = {}
	for place = 1, #flat, 2 do
		headers[flat[place]] = flat[place + 1]
	end
	return headers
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
	local status = if given_status then to_int(given_status) else 200
	local headers = flat_headers(response.headers)
	local body = response.body
	return STATUS_TEXTS[status] or `{status} Status`, headers, if is_text(body) then tostring(body) else ""
end

local function answer_of_error(problem: unknown): (string, { string }, string)
	local text = if is_text(problem) then until_zero(tostring(problem)) else "Server error"
	return STATUS_TEXTS[500], {}, "Server error: " .. text
end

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

-- For `server:upgrade(request)` with the server that `serve` gives.
local function upgrade(...: any): boolean
	local base, request = ...
	check_tables(base, request, select("#", ...))
	return false
end

-- The same with the server that a handler gets. As in Lute, this one checks nothing.
local function upgrade_this(): boolean
	return false
end

local function handle(number: number, handler: Handler?, base: Server)
	if not handler then
		server.respond(number, STATUS_TEXTS[404], {}, "No handler configured")
		return
	end

	local method, path, body, headers, query = server.request(number)
	local request: ReceivedRequest = {
		method = method,
		path = path,
		query = named_headers(query),
		headers = named_headers(headers),
		body = body,
	}
	setmetatable(request :: any, {})
	local server_of_request: Server = setmetatable({ upgrade = upgrade_this }, { __index = base }) :: any
	local is_over = false

	local function finish(ok: boolean, ...: any)
		local problem: any = ...
		local status, headers, body = "", {}, ""
		if ok then
			local count = select("#", ...)
			local response = if count > 0 then (select(count, ...)) else nil
			ok, status, headers, body = pcall(answer_of, response)
			problem = status
		end
		-- What reads the response can wait, and the request can be stopped meanwhile.
		if is_over then
			return
		end
		if not ok then
			status, headers, body = answer_of_error(problem)
		end
		server.respond(number, status, headers, body)
		-- Not before: a request can be stopped at any call, and is answered below if it was not here.
		is_over = true
	end
	requests.spawn(function()
		finish(pcall(handler, request, server_of_request))
	end, function(reason)
		if not is_over then
			is_over = true
			server.respond(number, answer_of_error(reason))
		end
	end, server.waited(number))
end

-- Until the server is closed, this keeps the program running.
local function run(listening: number, handler: Handler?, base: Server)
	while true do
		local number = server.next_request(listening)
		if not number then
			return
		end
		handle(number, handler, base)
	end
end

-- An error is for the caller of `serve`.
local function check_encryption(tls: any)
	if type(tls) ~= "table" then
		return
	end
	for _, name in { "certfilename", "keyfilename" } do
		if not is_text(tls[name]) then
			error(`tls config requires '{name}' (string)`, 3)
		end
	end
end

local function serve(config: Handler | Configuration): Server
	local options: any = if type(config) == "table" then config else { handler = config }
	local hostname = if is_text(options.hostname) then until_zero(tostring(options.hostname)) else "127.0.0.1"
	local port = to_int(tonumber(options.port) or 3000)
	check_encryption(options.tls)
	local handler: Handler? = if type(options.handler) == "function" then options.handler else nil
	if not handler and type(options.websocket) ~= "table" then
		error(
			if type(config) == "table"
				then "config table requires a handler function, websocket config, or both"
				else "serve requires a handler function or config table",
			2
		)
	end

	local is_listening, listening, used_port = false, 0, 0
	if port >= 0 then
		is_listening, listening, used_port = pcall(server.listen)
	end
	if not is_listening then
		error(`failed to listen on port {port}, is it already in use? consider the reuseport option`, 2)
	end
	local base: Server = {
		hostname = hostname,
		port = used_port,
		close = function()
			return server.close(listening)
		end,
		upgrade = upgrade,
	}
	task.spawn(run, listening, handler, base)
	return base
end

return table.freeze({ serve = serve })
