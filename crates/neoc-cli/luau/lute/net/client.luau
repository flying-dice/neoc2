--!strict
-- `@lute/net/client`.
local net = require("@rust/lute").net
local task = require("@neoc/task")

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

-- As Rust takes them: each name, and behind it the value. As in Lute, a number counts as its text, and all else is left out.
local function names_and_values(headers: unknown): { string }
	local texts = {}
	if type(headers) == "table" then
		for name, value in headers :: { [unknown]: unknown } do
			if (type(name) == "string" or type(name) == "number") and (type(value) == "string" or type(value) == "number") then
				table.insert(texts, tostring(name))
				table.insert(texts, tostring(value))
			end
		end
	end
	return texts
end

local function text_or(value: unknown, default: string): string
	return if type(value) == "string" or type(value) == "number" then tostring(value) else default
end

-- The names are in lower case, and a script finds a header by any other way to write it too.
local headers_metatable = {
	__index = function(headers: { [string]: string }, name: unknown): string?
		return if type(name) == "string" then rawget(headers, string.lower(name)) else nil
	end,
}

local function request(url: string, metadata: Metadata?): Response
	local given: Metadata = if type(metadata) == "table" then metadata else {}
	local status, headers, body = net.client.request(
		url,
		text_or(given.method, "GET"),
		names_and_values(given.headers),
		text_or(given.body, "")
	)
	local by_name: { [string]: string } = {}
	for place = 1, #headers, 2 do
		by_name[headers[place]] = headers[place + 1]
	end
	return {
		body = body,
		headers = setmetatable(by_name, headers_metatable) :: any,
		status = status,
		ok = status >= 200 and status < 300,
	}
end

-- Calls the function for each thing that happens to the socket, each in a coroutine of its own, so that one that waits
-- does not hold up the others.
local function listen(socket: number, options: WebSocketOptions)
	local function call(callback: ((...any) -> ())?, ...: any)
		if type(callback) == "function" then
			task.spawn(callback, ...)
		end
	end
	call(options.onopen)
	repeat
		local kind, _, _, body, code = net.client.next_event(socket)
		if kind == "text" then
			call(options.onmessage, body)
		elseif kind == "bytes" then
			call(options.onmessage, buffer.fromstring(body))
		elseif kind == "error" then
			call(options.onerror, body)
		elseif kind == "close" then
			call(options.onclose, code, body)
		end
	until kind == "close"
end

local function websocket(url: string, options: WebSocketOptions?): WebSocket
	-- What a script changes in its table later does not count.
	local given: WebSocketOptions = if type(options) == "table" then table.clone(options) else {}
	local socket = net.client.connect(url, names_and_values(given.headers))
	local is_closed = false
	-- Later, so that the script has the socket in a variable before `onopen` runs.
	task.defer(function()
		listen(socket, given)
		is_closed = true
	end)
	return table.freeze({
		send = function(_: WebSocket, data: string | buffer)
			if is_closed then
				error("Invalid or closed websocket", 2)
			end
			local is_text = type(data) ~= "buffer"
			local bytes = if type(data) == "buffer" then buffer.tostring(data) else data
			if net.socket.send(socket, bytes, is_text) == 0 then
				error("the websocket is closed, or too much waits to be sent", 2)
			end
		end,
		close = function(_: WebSocket)
			if not is_closed then
				is_closed = true
				-- As in Lute, the server gets no code: 1005 stands for none.
				net.socket.close(socket, 1005, "")
			end
		end,
	})
end

return table.freeze({
	request = request,
	websocket = websocket,
})
