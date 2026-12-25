-- Runs around every `.config.luau`, in the VM that Luau has for it. Gets the configuration as a function, and
-- returns the one to run in its place. What Luau does with the result has no limit of time, stack or memory, so
-- this refuses what no configuration needs.
local configuration = ...

local MAX_DEPTH = 100
-- In bytes. Each value counts for about what Luau needs to keep it, and a text also for its length.
local MAX_SIZE = 10_000_000
local SIZE_OF_VALUE = 100
local size = 0

-- What is there twice counts twice, because Luau copies it for each.
local function check(value, tablesAround)
	size += SIZE_OF_VALUE + (if type(value) == "string" then #value else 0)
	if size > MAX_SIZE then
		error(`a configuration cannot be larger than {MAX_SIZE} bytes`, 0)
	elseif type(value) == "table" then
		if tablesAround == MAX_DEPTH then
			error(`a configuration cannot have more than {MAX_DEPTH} tables inside each other`, 0)
		end
		for key, inner in next, value do
			check(key, tablesAround + 1)
			check(inner, tablesAround + 1)
		end
	elseif type(value) == "string" and string.find(value, "\0", 1, true) then
		-- Luau cuts a text there, so that an alias could lead to another file.
		error("a text in a configuration cannot have a zero byte", 0)
	end
end

local function finish(isOk, ...)
	local result = ...
	if isOk then
		check(result, 0)
		return ...
	end
	-- Luau makes a text of the error. If that is not possible, it ends the process.
	local isTextOrNumber = type(result) == "string" or type(result) == "number"
	error(if isTextOrNumber then result else "the error of a configuration must be a text", 0)
end

return function()
	return finish(pcall(configuration))
end
