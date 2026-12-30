--!strict
-- What scripts load, as `init.luau` of the package.
local native = require("@self/native")

export type Gate = native.Gate

-- Another thread runs `native.drain`, at some time. The gate can be gone before that, so its reader is claimed now. `claim` is here for
-- the whole wait, and if that never begins, the reader goes with it.
local function drain(number: number): string
	local claim = native.claim(number)
	local text = native.drain(claim:number())
	return text
end

-- First what the script has printed, or it could come out behind the report.
local function report(number: number)
	native.flush_output()
	native.report(number)
end

return table.freeze({
	open = native.open,
	report = report,
	drain = drain,
})
