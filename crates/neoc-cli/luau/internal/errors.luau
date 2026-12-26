--!strict
-- For the files in `luau/lute`. The crate `lute` raises a table with a code, but an error of `@lute` is a text, as in Lute.

local function pass_on(level: number, ok: boolean, ...: any): ...any
	if ok then
		return ...
	end
	local problem = ...
	if type(problem) == "table" then
		error(problem.message, if level == 0 then 0 else level + 2)
	elseif problem == "not enough memory" then
		error(problem, 0)
	end
	-- A wrong argument is always an error at the line of the caller.
	error(problem, math.max(level, 1) + 2)
end

-- Gives the function of the crate with such errors. Lute puts the line of the script in front of an error, unless the function waits for
-- the system. So `level` is 0 for one that waits. Otherwise it says who the error is for: 1 is the caller of the function, 2 is the caller of that one.
local function with_texts<A..., R...>(action: (A...) -> R..., level: number): (A...) -> R...
	return function(...: any): ...any
		return pass_on(level, pcall(action, ...))
	end :: any
end

return table.freeze({ with_texts = with_texts })
