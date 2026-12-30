--!strict
-- What scripts load, as `init.luau` of the package.
local native = require("@self/native")

export type Bell = {
	read arguments: { string },
	read ring: (text: string) -> (),
	read leave: (status: number) -> (),
}

-- A package cannot find the arguments of the script, so the script passes its own `...`.
local function open(...: string): Bell
	return table.freeze({
		arguments = table.freeze({ ... }),
		ring = native.ring,
		leave = native.leave,
	})
end

return table.freeze({ open = open })
