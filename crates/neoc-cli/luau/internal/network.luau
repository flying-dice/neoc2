--!strict
--!optimize 1
-- For the files in `luau/lute/net`: what the client and the server have in common.
local arguments = require("@internal/arguments")
local is_text, refuse_type = arguments.is_text, arguments.refuse_type

local INT_MIN, INT_MAX = -2 ^ 31, 2 ^ 31 - 1

-- As a number that C++ puts in an `int`. It does not define what one without room becomes. In Lute on x86-64 it is the smallest.
local function to_int(value: number): number
	local whole = if value < 0 then math.ceil(value) else math.floor(value)
	return if whole >= INT_MIN and whole <= INT_MAX then whole else INT_MIN
end

-- As the crate takes headers: each name with its value behind it. As in Lute, anything else than texts and numbers is left out.
local function flat_headers(headers: unknown, can_have_numbers: boolean): { string }
	local flat = {}
	if type(headers) ~= "table" then
		return flat
	end
	for name, value in next, headers :: { [unknown]: unknown } do
		if is_text(name) and is_text(value) then
			if type(name) == "number" and not can_have_numbers then
				-- Lute makes a text of the name while it goes through the table, and then does not find the way on.
				error("invalid key to 'next'", 0)
			end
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

-- Call this from a function that a script calls, as for `refuse_type`.
local function check_handle(handle: unknown, caller: string, count: number)
	if count == 0 then
		error(`missing argument #1 to '{caller}' (userdata expected)`, 3)
	end
	if type(handle) ~= "userdata" then
		refuse_type(handle, 1, caller, "userdata")
	end
end

-- The same. Gives the content of a message, and whether that is a text.
local function check_payload(payload: unknown, caller: string): (string, boolean)
	if type(payload) == "buffer" then
		return buffer.tostring(payload :: buffer), false
	end
	if not is_text(payload) then
		refuse_type(payload, 2, caller, "string or buffer")
	end
	return tostring(payload), true
end

local function check_payload_count(count: number)
	if count ~= 2 then
		error("websocket send expects exactly 1 payload argument", 3)
	end
end

return table.freeze({
	check_handle = check_handle,
	check_payload = check_payload,
	check_payload_count = check_payload_count,
	flat_headers = flat_headers,
	named_headers = named_headers,
	to_int = to_int,
})
