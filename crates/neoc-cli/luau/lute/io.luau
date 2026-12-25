--!strict
-- `@lute/io`.
local io = require("@rust/lute").io
local program = require("@neoc/program")

return table.freeze({
	write = function(...: string)
		-- `print` has a buffer of its own, which goes first to keep the order.
		local texts = table.pack(...)
		for place = 1, texts.n do
			if texts[place] == nil then
				error(`invalid argument #{place} to 'write' (string expected, got nil)`, 2)
			end
		end
		program.flush_output()
		io.write({ ... })
	end,
	read = function(): string
		program.flush_output()
		return io.read()
	end,
})
