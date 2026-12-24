-- Runs around every `.config.luau`, in the VM that Luau has for it. Gets the configuration as a function, and
-- returns the one to run in its place.
local configuration = ...
local checked = {}

local function check(value)
	-- Luau cuts a text at a zero byte, so that an alias could lead to another file.
	if type(value) == "string" and string.find(value, "\0", 1, true) then
		error("a text in a configuration cannot have a zero byte", 0)
	elseif checked[value] == "open" then
		error("a table in a configuration cannot be inside itself", 0)
	elseif type(value) == "table" and not checked[value] then
		checked[value] = "open"
		for key, inner in next, value do
			check(key)
			check(inner)
		end
		checked[value] = "done"
	end
end

local function finish(isOk, ...)
	local result = ...
	if isOk then
		check(result)
		return ...
	end
	-- Any other value as an error ends the process, because Luau takes it for a text.
	error(if type(result) == "string" then result else "the error of a configuration must be a text", 0)
end

return function()
	return finish(pcall(configuration))
end
