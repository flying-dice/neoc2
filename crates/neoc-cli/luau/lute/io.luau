--!strict
-- `@lute/io`.
local io = require("@rust/lute").io
local program = require("@neoc/program")

return table.freeze({
	write = function(...: string)
		-- `print` has a buffer of its own, which goes first to keep the order.
		program.flush_output()
		io.write({ ... })
	end,
	read = function(): string
		program.flush_output()
		return io.read()
	end,
})
