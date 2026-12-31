--!strict
--!optimize 1
local native = require("@neocloud-host/unicode")

return table.freeze({
	-- For comparing texts without regard to case.
	fold = native.fold :: (text: string) -> string,
	-- What people see as single characters.
	graphemes = native.graphemes :: (text: string) -> { string },
	grapheme_count = native.grapheme_count :: (text: string) -> number,
})
