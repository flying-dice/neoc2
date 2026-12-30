--!strict
--!optimize 1
-- For the files in `luau/lute`. An error of `src/crypto.rs` is a table with a code, but one of `@lute` is a text, as in Lute.

-- Luau's C API cuts an error with a line after so many bytes.
local LONGEST_WITH_LINE = 511

local function pass_on(level: number, ok: boolean, ...: any): ...any
	if ok then
		return ...
	end
	local problem = ...
	if type(problem) == "table" then
		error(string.sub(problem.message, 1, LONGEST_WITH_LINE), level + 2)
	end
	-- That there is no memory, or that NeoCloud refuses the function. These files check all arguments, so it is no wrong argument.
	error(problem, 0)
end

-- Gives the function with such errors. `level` says whose line is in front: 1 for whoever calls the function, 2 for the caller of
-- that one, and so on.
local function with_text_errors<A..., R...>(action: (A...) -> R..., level: number): (A...) -> R...
	return function(...: any): ...any
		return pass_on(level, pcall(action, ...))
	end :: any
end

return table.freeze({ with_text_errors = with_text_errors })
