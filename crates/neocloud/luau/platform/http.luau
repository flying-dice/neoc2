--!strict
--!optimize 1
-- `@neocloud/http`: the requests of an app with a manifest, which come from `src/serving.rs`.
local server = require("@neocloud-host/server")
local requests = require("@neocloud-host/requests")
local task = require("@neocloud-host/task")
local handles = require("@neocloud-host/handles")
local json = require("@neocloud-platform/json")

export type Request = {
	method: string,
	-- In the app, from its `/` on, and as it was sent: nothing decodes it.
	path: string,
	-- Without the `?`.
	query: string,
	header: (self: Request, name: string) -> string?,
	param: (self: Request, name: string) -> string?,
	text: (self: Request) -> string,
	json: (self: Request) -> any,
	length: (self: Request) -> number,
}

export type Response = { status: number }

export type Handler = (request: Request) -> any

local TEXT = "text/plain; charset=utf-8"
local JSON = "application/json"
-- The reason is for whoever has the server.
local FAILED = "the app could not answer this request"
local TOO_LATE = "the app did not answer in time"

type Content = { headers: { string }, body: string }
type Answer = { status: number, headers: { string }, body: string }

-- What scripts see of a request or response leads to the rest only here.
local contents: { [any]: Content } = setmetatable({}, { __mode = "k" }) :: any
local answers: { [any]: Answer } = setmetatable({}, { __mode = "k" }) :: any

-- For a method that a script calls: the error is at the line of the script.
local function content_of(request: any): Content
	return if request ~= nil and contents[request] then contents[request] else error("Request expected", 3)
end

local function check_name(name: unknown)
	if type(name) ~= "string" then
		error(`a name expected, got a value of the type {typeof(name)}`, 3)
	end
end

local RequestMethods = {}

-- The first one with this name that is a text of visible characters.
function RequestMethods.header(self: any, name: string): string?
	local headers = content_of(self).headers
	check_name(name)
	local wanted = string.lower(name)
	for place = 1, #headers, 2 do
		local value = headers[place + 1]
		if headers[place] == wanted and not string.find(value, "[^\t\32-\126]") then
			return value
		end
	end
	return nil
end

-- The first one with this name behind the `?`, decoded.
function RequestMethods.param(self: any, name: string): string?
	content_of(self)
	check_name(name)
	return server.param(self.query, name)
end

-- What is no UTF-8 becomes `U+FFFD`.
function RequestMethods.text(self: any): string
	return server.lossy_text(content_of(self).body)
end

function RequestMethods.json(self: any): any
	return json.parse(2, content_of(self).body, "the body is not JSON")
end

-- In bytes.
function RequestMethods.length(self: any): number
	return #content_of(self).body
end

-- Without `__metatable`, because Luau freezes no table that has one.
local RequestType = table.freeze({ __index = table.freeze(RequestMethods) })

local ResponseType = table.freeze({
	__index = function(self: any, name: unknown): number?
		return if name == "status" then answers[self].status else nil
	end,
	__metatable = "a response",
	__type = "Response",
})

local function flat_headers(headers: any): { string }
	local flat = {}
	if headers == nil then
		return flat
	end
	if type(headers) ~= "table" then
		error("the headers of a response are a table", 3)
	end
	for name, value in next, headers :: { [unknown]: unknown } do
		if type(name) ~= "string" or (type(value) ~= "string" and type(value) ~= "number") then
			error("the headers of a response are texts by their names", 3)
		end
		table.insert(flat, name)
		table.insert(flat, tostring(value))
	end
	return flat
end

local function has_content_type(headers: { string }): boolean
	for place = 1, #headers, 2 do
		if string.lower(headers[place]) == "content-type" then
			return true
		end
	end
	return false
end

-- With a text as it is, or with a JSON handle or plain data as JSON.
local function response(status: number, body: any?, headers: { [string]: string }?): Response
	if type(status) ~= "number" or status % 1 ~= 0 or status < 200 or status > 999 then
		error("the status of a response is a whole number from 200 to 999", 2)
	end
	local flat = flat_headers(headers)
	local kind = if type(body) == "string" then TEXT else JSON
	local content = ""
	if type(body) == "string" then
		content = body
	elseif body ~= nil then
		content = json.encode(2, body)
	end
	if body ~= nil and not has_content_type(flat) then
		table.insert(flat, "content-type")
		table.insert(flat, kind)
	end
	local made = handles.new(ResponseType)
	answers[made] = { status = status, headers = flat, body = content }
	return made
end

-- For what a handler has returned.
local function answer_of(result: any): Answer
	if result == nil then
		return { status = 204, headers = {}, body = "" }
	elseif answers[result] then
		return answers[result]
	elseif type(result) == "string" then
		return { status = 200, headers = { "content-type", TEXT }, body = result }
	elseif type(result) == "table" or type(result) == "userdata" then
		return { status = 200, headers = { "content-type", JSON }, body = json.encode(0, result) }
	end
	error(`a handler returns a text, JSON, a response or nil, and not a value of the type {typeof(result)}`, 0)
end

-- As an error that nobody catches, which the server writes down with the name of the app.
local function report(problem: unknown)
	local ok, text = pcall(tostring, problem)
	task.spawn(function()
		error(if ok then text else "an error without a text", 0)
	end)
end

local handler: Handler? = nil

local function handle(number: number, answer: Handler)
	local method, path, query, headers, body = server.received(number)
	local request: any = table.freeze(setmetatable({ method = method, path = path, query = query }, RequestType))
	contents[request] = { headers = headers, body = body }
	local is_over = false

	local function finish(ok: boolean, result: any)
		local made: any = result
		if ok then
			ok, made = pcall(answer_of, result)
		end
		-- The request can be stopped at any call, and is answered below then.
		if is_over then
			return
		end
		if ok then
			server.respond(number, tostring(made.status), made.headers, made.body)
		else
			server.respond(number, "500", { "content-type", TEXT }, FAILED)
		end
		is_over = true
		if not ok then
			report(made)
		end
	end
	requests.spawn(function()
		finish(pcall(answer, request))
	end, function(reason)
		if not is_over then
			is_over = true
			server.respond(number, "504", { "content-type", TEXT }, TOO_LATE)
			report(reason)
		end
	end, server.waited(number))
end

return table.freeze({
	api = table.freeze({
		-- There is one handler. Another call replaces it.
		on_request = function(new_handler: Handler)
			if type(new_handler) ~= "function" then
				error("`on_request` takes a function", 2)
			end
			handler = new_handler
		end,
		response = response,
	}),
	-- Returns once the server wants no more.
	start = function()
		if not handler then
			error("it ended without `on_request` of `@neocloud/http`", 0)
		end
		local listening = server.listen()
		while true do
			local number = server.next_request(listening)
			if not number then
				return
			end
			handle(number, handler :: Handler)
		end
	end,
})
