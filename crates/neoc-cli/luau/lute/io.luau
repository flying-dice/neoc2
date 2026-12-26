--!strict
-- `@lute/io`.
local io = require("@rust/lute").io
local errors = require("@internal/errors")
local output = require("@neoc/output")

local read = errors.with_text_errors(io.read, errors.NO_LINE)
local write = errors.with_text_errors(io.write, errors.NO_LINE)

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
		local text = table.concat(texts)
		if text == "" then
			return
		end
		-- `print` has a buffer of its own, which goes first to keep the order.
		output.flush()
		write(text)
		io.give_way()
	end,
	read = function(): string
		output.flush()
		return read()
	end,
})
