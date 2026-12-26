--!strict
-- For the files in `luau/lute`: checks what a script passes, with the errors that `luaL_check...` has in Lute. Each function here is for one
-- that the script calls itself, whose name is `caller`, and an error is at the line of the script.

-- For another one of these functions, which the caller calls.
local function refuse_type(value: unknown, place: number, caller: string, expected: string): never
	error(`invalid argument #{place} to '{caller}' ({expected} expected, got {typeof(value)})`, 4)
end

-- Like Luau's own library, Lute takes a number for its text.
local function is_text(value: unknown): boolean
	return type(value) == "string" or type(value) == "number"
end

-- The text at this place in all that was passed.
local function text_at(place: number, caller: string, ...: any): string
	if place > select("#", ...) then
		error(`missing argument #{place} to '{caller}' (string expected)`, 3)
	end
	local value = (select(place, ...))
	if not is_text(value) then
		refuse_type(value, place, caller, "string")
	end
	return tostring(value)
end

return table.freeze({ is_text = is_text, refuse_type = refuse_type, text_at = text_at })
