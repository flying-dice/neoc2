--!strict
--!optimize 1
local native = require("@neocloud-host/log")

export type Field = string | number | boolean

return table.freeze({
	-- Writes a line to the log of the server: `log.warn("Docker refused a request", { status = 409 })`.
	warn = function(message: string, fields: { [string]: Field }?)
		if type(message) ~= "string" then
			error("the message of a warning is a text", 2)
		end
		if fields == nil then
			native.warn(message)
			return
		end
		if type(fields) ~= "table" then
			error("the fields of a warning are a table", 2)
		end
		local names: { string } = {}
		for name, value in next, fields :: { [any]: any } do
			local kind = type(value)
			if type(name) ~= "string" or (kind ~= "string" and kind ~= "number" and kind ~= "boolean") then
				error("the fields of a warning are texts, numbers and booleans by their names", 2)
			end
			table.insert(names, name)
		end
		if #names == 0 then
			native.warn(message)
			return
		end
		-- If there are too many, the same ones are left out each time.
		table.sort(names)
		local flat: { string } = {}
		for _, name in names do
			table.insert(flat, name)
			table.insert(flat, tostring(rawget(fields :: any, name)))
		end
		native.warn(message, flat)
	end,
})
