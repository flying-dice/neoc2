--!strict
-- `@lute/process`. Lute's `run`, `system` and `env` are not built yet.
local process = require("@rust/lute").process
local program = require("@neoc/program")
local with_texts = require("@internal/errors").with_texts

local args: { string } = {}
for place = 1, program.argument_count() do
	args[place] = program.argument(place - 1)
end

return table.freeze({
	args = table.freeze(args),
	cwd = with_texts(process.current_directory, 1),
	homedir = with_texts(process.home_directory, 1),
	execPath = with_texts(process.executable_path, 1),
	exit = function(code: number?): never
		return program.exit(if code == nil then 0 else code)
	end,
})
