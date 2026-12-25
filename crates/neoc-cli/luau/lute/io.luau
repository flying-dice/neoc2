--!strict
-- `@lute/io`.
local io = require("@rust/lute").io
local program = require("@neoc/program")

return table.freeze({
	write = function(...: string)
		-- `{ ... }` alone would lose a `nil` at the end without an error.
		local texts = table.pack(...)
		for place = 1, texts.n do
			if texts[place] == nil then
				error(`invalid argument #{place} to 'write' (string expected, got nil)`, 2)
			end
		end
		-- `print` has a buffer of its own, which goes first to keep the order.
		program.flush_output()
		io.write(texts :: any)
	end,
	read = function(): string
		program.flush_output()
		return io.read()
	end,
})
