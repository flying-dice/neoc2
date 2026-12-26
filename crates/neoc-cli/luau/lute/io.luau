--!strict
-- `@lute/io`.
local io = require("@rust/lute").io
local output = require("@neoc/output")

return table.freeze({
	write = function(...: string)
		-- `{ ... }` alone would lose a `nil` at the end without an error.
		local texts = table.pack(...)
		for place = 1, texts.n do
			local text: unknown = texts[place]
			if type(text) ~= "string" and type(text) ~= "number" then
				error(`invalid argument #{place} to 'write' (string expected, got {typeof(text)})`, 2)
			end
			texts[place] = tostring(text)
		end
		-- `print` has a buffer of its own, which goes first to keep the order.
		output.flush()
		io.write(texts :: any)
	end,
	read = function(): string
		output.flush()
		return io.read()
	end,
})
