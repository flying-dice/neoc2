--!strict
-- What scripts load, as `init.luau` of the package. The library cannot call Luau, so this joins what it has of its own and what it gets
-- from neoc.
local native = require("@self/native")
local neoc = native.neoc

-- Writes at once. First what the script has printed, or it could come out behind this line.
local function say(line: string)
	neoc.flush_output()
	native.say(line)
end

-- The thread of the library can write the line at once, so this does the same first.
local function queue(line: string)
	neoc.flush_output()
	native.queue(line)
end

return table.freeze({
	say = say,
	queue = queue,
	hold = native.hold,
	hang = native.hang,
	flush_output = neoc.flush_output,
	exit = neoc.exit,
	read_input = neoc.read_input,
})
