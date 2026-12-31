--!strict
--!optimize 1
local native = require("@neocloud-host/uuid")

return table.freeze({
	-- A new random one.
	v4 = native.v4 :: () -> string,
})
