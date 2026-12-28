--!strict
--!optimize 1
-- For the files in `luau/lute`. An error of the crate `lute` is a table with a code, but one of `@lute` is a text, as in Lute.

-- For what goes wrong with reading and writing itself. As in Lute, no such error has the line of the script in front.
local NO_LINE = 0

-- Luau's C API cuts an error with a line after so many bytes.
local LONGEST_WITH_LINE = 511

local function pass_on(level: number, ok: boolean, ...: any): ...any
	if ok then
		return ...
	end
	local problem = ...
	if type(problem) == "table" then
		if level == NO_LINE then
			error(problem.message, 0)
		end
		error(string.sub(problem.message, 1, LONGEST_WITH_LINE), level + 2)
	end
	-- That there is no memory, or a panic in the crate. These files check all arguments, so it is no wrong argument.
	error(problem, 0)
end

-- Gives the function of the crate with such errors. `level` says whose line is in front: 1 for whoever calls the function, 2 for the
-- caller of that one, and so on, or `NO_LINE`.
local function with_text_errors<A..., R...>(action: (A...) -> R..., level: number): (A...) -> R...
	return function(...: any): ...any
		return pass_on(level, pcall(action, ...))
	end :: any
end

return table.freeze({ NO_LINE = NO_LINE, with_text_errors = with_text_errors })
