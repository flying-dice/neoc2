--!strict
-- `@lute/process`. Lute's `run`, `system` and `env` are not built yet.
local process = require("@rust/lute").process
local program = require("@neoc/program")

local args: { string } = {}
for place = 1, process.argument_count() do
	args[place] = process.argument(place - 1)
end

return table.freeze({
	args = table.freeze(args),
	cwd = process.current_directory,
	homedir = process.home_directory,
	execPath = process.executable_path,
	exit = function(code: number?): never
		return program.exit(if code == nil then 0 else code)
	end,
})
