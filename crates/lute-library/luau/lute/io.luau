--!strict
--!optimize 1
-- `@lute/io`.
local stdio = require("@neoc/stdio")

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
		return stdio.written(stdio.start_to_write(text))
	end,
	read = function(): string
		stdio.start_to_flush()
		return stdio.read()
	end,
})
