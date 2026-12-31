--!strict
--!optimize 1
local native = require("@neocloud-host/env")

return table.freeze({
	-- One of the `vars` in the manifest, and `nil` for any other name. Nothing here reads the environment of the server.
	get = native.get :: (name: string) -> string?,
})
