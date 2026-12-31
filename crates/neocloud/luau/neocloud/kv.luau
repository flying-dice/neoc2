--!strict
--!optimize 1
--[[
`@neocloud/kv`: the app's own values by key, through `src/kv.rs`. No other app sees them.

	kv.put("settings", { theme = "dark" })
	print(kv.get("settings"):get("theme"))
	kv.delete("settings")
]]
local native = require("@neocloud-host/kv")
local json = require("@neocloud-platform/json")
local shared = require("@neocloud-platform/registry")

local check_key, run = shared.check_key, shared.run

return table.freeze({
	-- A text, number or boolean as it is, a JSON handle for an object or array, and `nil` for `null` and for what is not there.
	get = function(key: string): any
		check_key(key)
		return json.found(run(native.get, key))
	end,
	-- In place of an earlier value. `value` is plain data or a JSON handle.
	put = function(key: string, value: any, options: nil)
		check_key(key)
		shared.check_no_options(options)
		run(native.put, key, shared.tokens_of(value))
	end,
	-- Whether it was there.
	delete = function(key: string): boolean
		check_key(key)
		return run(native.delete, key)
	end,
})
