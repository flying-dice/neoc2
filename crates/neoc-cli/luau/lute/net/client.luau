--!strict
--!optimize 1
-- `@lute/net/client`. libcurl does the work, as in Lute.
local client = require("@rust/lute").net_client
local handles = require("@neoc/handles")
local task = require("@neoc/task")
local arguments = require("@internal/arguments")
local errors = require("@internal/errors")
local network = require("@internal/network")

local is_text, text_at = arguments.is_text, arguments.text_at

export type Metadata = {
	method: string?,
	body: string?,
	headers: { [string]: string }?,
}

export type Response = {
	body: string,
	headers: { [string]: string },
	status: number,
	ok: boolean,
}

export type WebSocketOptions = {
	headers: { [string]: string }?,
	onopen: (() -> ())?,
	onmessage: ((message: string | buffer) -> ())?,
	onclose: ((code: number, reason: string) -> ())?,
	onerror: ((error: string) -> ())?,
}

export type WebSocket = {
	send: (self: WebSocket, data: string | buffer) -> (),
	close: (self: WebSocket) -> (),
}

-- An address of a file needs the permission of `@lute/fs` too, so only then is this loaded.
local function functions_for(url: string)
	if client.is_file(url) then
		local files = require("@rust/lute").fs
		return files.request_file, files.connect_file
	end
	return client.request, client.connect
end

local function fail_as_request(problem: string): string
	return "network request failed: " .. problem
end

local function request_of(url: string, method: string, body: string, headers: { string })
	local request = functions_for(url)
	return request(url, method, body, headers)
end

-- What `pcall` gives of a request.
local function checked(ok: boolean, ...: any): ...any
	if not ok then
		local problem = ...
		error(if type(problem) == "table" then fail_as_request(problem.message) else problem, 0)
	end
	return ...
end

local function text_or(value: unknown, other: string): string
	return if is_text(value) then tostring(value) else other
end

local function request(...: any): Response
	local url = text_at(1, "request", ...)
	local options = select(2, ...)
	local method, sent, headers = "GET", "", {}
	if type(options) == "table" then
		method = text_or(options.method, method)
		sent = text_or(options.body, sent)
		headers = network.flat_headers(options.headers, false)
	end
	local body, status, received = checked(pcall(request_of, url, method, sent, headers))
	return {
		body = body,
		headers = network.named_headers(received),
		status = status,
		ok = status >= 200 and status < 300,
	}
end

-- The number that the crate has for each.
local numbers: { [WebSocket]: number } = setmetatable({}, { __mode = "k" }) :: any

local send_or_fail = errors.with_text_errors(client.send, errors.NO_LINE)
local close_or_fail = errors.with_text_errors(client.close, errors.NO_LINE)

local function send(...: any)
	network.check_payload_count(select("#", ...))
	local socket, payload = ...
	network.check_handle(socket, "WebSocketHandle.send", 2)
	local number = numbers[socket]
	if not number or client.is_closed(number) then
		error("Invalid or closed websocket", 2)
	end
	local content, is_content_text = network.check_payload(payload, "WebSocketHandle.send")
	-- It can have closed since.
	if not send_or_fail(number, content, is_content_text) then
		error("Invalid or closed websocket", 2)
	end
end

local function close(...: any)
	local socket = ...
	network.check_handle(socket, "WebSocketHandle.close", select("#", ...))
	local number = numbers[socket]
	if not number then
		error("Invalid websocket", 2)
	end
	close_or_fail(number)
end

local methods = { send = send, close = close }
local metatable = {
	__index = function(_, name)
		return methods[name]
	end,
	__type = "WebSocketHandle",
}

local function if_function(value: any): (...any) -> ()
	return if type(value) == "function" then value else function() end
end

-- Until it is closed, this keeps the program running. Each callback gets a coroutine of its own, so none holds up the others.
local function tell(number: number, callbacks: { [string]: (...any) -> () })
	while true do
		local kind, content, code = client.next_event(number)
		if kind == "text" then
			task.defer(callbacks.onmessage, content)
		elseif kind == "bytes" then
			task.defer(callbacks.onmessage, buffer.fromstring(content))
		elseif kind == "open" then
			task.defer(callbacks.onopen)
		elseif kind == "error" then
			task.defer(callbacks.onerror, content)
		elseif kind == "failed" then
			return
		else
			task.defer(callbacks.onclose, code, content)
			return
		end
	end
end

local function connect_and_tell(url: string, headers: { string }, callbacks: { [string]: (...any) -> () }): number
	local _, connect = functions_for(url)
	local number = connect(url, headers)
	-- As in Lute, the callbacks hear of the socket even if the coroutine that waits here is closed.
	task.spawn(tell, number, callbacks)
	client.wait_for_connection(number)
	return number
end

local connect = errors.with_text_errors(connect_and_tell, errors.NO_LINE)

local function websocket(...: any): WebSocket
	local url = text_at(1, "websocket", ...)
	local given = select(2, ...)
	local options = if type(given) == "table" then given else {}
	local headers = network.flat_headers(options.headers, false)
	local callbacks = {}
	for _, name in { "onopen", "onmessage", "onclose", "onerror" } do
		callbacks[name] = if_function(options[name])
	end
	local number = connect(url, headers, callbacks)
	local socket = handles.with_metatable(metatable)
	numbers[socket] = number
	return socket
end

return table.freeze({ request = request, websocket = websocket })
