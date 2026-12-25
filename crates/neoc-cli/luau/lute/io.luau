--!strict
-- `@lute/io`.
local io = require("@rust/lute").io
local program = require("@neoc/program")

return table.freeze({
	write = function(...: string)
		-- What the script has printed before comes before.
		program.flush_output()
		io.write({ ... })
	end,
	read = function(): string
		program.flush_output()
		return io.read()
	end,
})
