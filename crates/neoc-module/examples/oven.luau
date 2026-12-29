--!strict
-- What scripts load, as `init.luau` of the package. The library cannot call Luau, so this joins its calls.
local native = require("@self/native")

local Oven = {}
Oven.__index = Oven

export type Oven = typeof(setmetatable({} :: { native: native.Oven }, Oven))

-- `self` holds the native oven for the whole wait, so the collector cannot close it meanwhile.
function Oven.bake(self: Oven, name: string, ticks: number, milliseconds: number?): string
	local ticket = self.native:start(name, ticks, milliseconds or 10000)
	while true do
		local loaf = native.wait(ticket)
		if loaf then
			return loaf
		end
	end
end

-- The callback runs here in Luau, between two loaves. So it can wait and bake, and its errors are the script's.
function Oven.bake_all(self: Oven, names: { string }, ticks: number, on_loaf: (loaf: string) -> ())
	for _, name in names do
		on_loaf(self:bake(name, ticks))
	end
end

function Oven.close(self: Oven)
	self.native:close()
end

return table.freeze({
	open = function(): Oven
		return setmetatable({ native = native.open() }, Oven)
	end,
})
