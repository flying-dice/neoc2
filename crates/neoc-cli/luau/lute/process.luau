--!strict
-- `@lute/process`, as in Lute 1.0.0 but for these points:
--
-- - A program that reads its standard input gets none, and so goes on. With `default` in Lute it waits for ever.
-- - `env` of `run` and `system` can have numbers as names. In Lute, a loop over them fails.
-- - What the system or the crate refuses is an error with a code, see `requirements/features/013-run-my-lute-project.feature`.
local lute = require("@rust/lute")
local program = require("@neoc/program")
local with_text_errors = require("@internal/errors").with_text_errors
local environment, process = lute.environment, lute.process

export type StdioKind = "default" | "inherit" | "none"
export type ProcessRunOptions = {
	cwd: string?,
	stdio: StdioKind?,
	env: { [string]: string }?,
}
export type ProcessSystemOptions = ProcessRunOptions & { system: string? }
export type ProcessResult = {
	stdout: string,
	stderr: string,
	ok: boolean,
	exitcode: number,
	signal: string?,
}

local args: { string } = {}
for place = 1, program.argument_count() do
	args[place] = program.argument(place - 1)
end

-- An error at the line of the script, from however deep in this file.
local function refuse(message: string): never
	local this_file = debug.info(1, "s")
	local level = 2
	while debug.info(level, "s") == this_file do
		level += 1
	end
	error(message, level)
end

-- For what is inside a table, Lute's errors have the place where it is on the stack.
local TOP_OF_STACK = -1
local BELOW_TOP_OF_STACK = -2

-- A number counts as its text. As in Lute, which has texts of C here, a text ends before its first zero byte.
local function to_text(value: unknown, caller: string, place: number): string
	if type(value) == "number" then
		return tostring(value)
	elseif type(value) ~= "string" then
		refuse(`invalid argument #{place} to '{caller}' (string expected, got {typeof(value)})`)
	end
	local zero = string.find(value, "\0", 1, true)
	return if zero then string.sub(value, 1, zero - 1) else value
end

-- As in Lute, an empty text is none.
local function to_optional_text(value: unknown, caller: string): string?
	local text = if value == nil then "" else to_text(value, caller, TOP_OF_STACK)
	return if text == "" then nil else text
end

type NormalizedOptions = { cwd: string?, shell: string?, stdio: string, variables: { string } }

-- All variables of the new program, as they are now: each name, and behind it the value. Of two with one name, the later one counts.
local function read_environment(env: unknown, caller: string): { string }
	local names_and_values = environment.all()
	if type(env) == "table" then
		for name, value in env :: { [unknown]: unknown } do
			table.insert(names_and_values, to_text(name, caller, BELOW_TOP_OF_STACK))
			table.insert(names_and_values, to_text(value, caller, TOP_OF_STACK))
		end
	elseif env ~= nil then
		refuse("process option 'env' must be a table")
	end
	return names_and_values
end

-- What `run` and `system` have in common.
local function read_options(options: unknown, caller: string): NormalizedOptions
	if options ~= nil and type(options) ~= "table" then
		refuse("process options must be a table")
	end
	local given = (options or {}) :: { [string]: unknown }
	local shell = to_optional_text(given.system, caller)
	local cwd = to_optional_text(given.cwd, caller)
	local stdio = to_optional_text(given.stdio, caller)
	local variables = read_environment(given.env, caller)
	return { cwd = cwd, shell = shell, stdio = stdio or "default", variables = variables }
end

local function to_process_result(status: number?, signal: number?, stdout: string, stderr: string): ProcessResult
	return {
		ok = status == 0,
		-- For a program that a signal has ended, Lute has 0 here.
		exitcode = status or 0,
		signal = if signal then tostring(signal) else nil,
		stdout = stdout,
		stderr = stderr,
	}
end

-- What a script changes here holds for all scripts of this program and the programs that they start. A loop goes over the variables as they are
-- when it begins.
local env = setmetatable({}, {
	__index = function(_, name: string): string?
		return environment.get(to_text(name, "__index", 2))
	end,
	__newindex = function(_, name: string, value: string?)
		environment.set(to_text(name, "__newindex", 2), if value == nil then nil else to_text(value, "__newindex", 3))
	end,
	__iter = function()
		local names_and_values = environment.all()
		local place = -1
		return function(): (string?, string?)
			place += 2
			return names_and_values[place], names_and_values[place + 1]
		end
	end,
})

return table.freeze({
	args = table.freeze(args),
	env = env,
	cwd = with_text_errors(process.current_directory, 1),
	homedir = with_text_errors(process.home_directory, 1),
	execPath = with_text_errors(process.executable_path, 1),
	exit = function(code: number?): never
		return program.exit(if code == nil then 0 else code)
	end,
	run = function(command: { string }, options: ProcessRunOptions?): ProcessResult
		if type(command) ~= "table" then
			refuse("process.run expects a table of arguments as the first parameter")
		end
		if #command == 0 then
			refuse("process.run requires a non-empty table of arguments")
		end
		local name = to_text(command[1], "run", TOP_OF_STACK)
		local arguments = {}
		for place = 2, #command do
			table.insert(arguments, to_text(command[place], "run", TOP_OF_STACK))
		end
		if name == "" then
			refuse("process.run requires a non-empty command as the first argument")
		end
		local settings = read_options(options, "run")
		-- The program can write to the same place, after what this script has printed so far.
		program.flush_output()
		return to_process_result(process.run(name, arguments, settings.cwd, settings.variables, settings.stdio))
	end,
	system = function(...: any): ProcessResult
		local command, options = ...
		if select("#", ...) == 0 then
			refuse("missing argument #1 to 'system' (string expected)")
		end
		local text = to_text(command, "system", 1)
		if text == "" then
			refuse("process.system requires a non-empty string as the command")
		end
		local settings = read_options(options, "system")
		local shell = settings.shell or environment.shell()
		program.flush_output()
		return to_process_result(process.run_in_shell(text, shell, settings.cwd, settings.variables, settings.stdio))
	end :: (command: string, options: ProcessSystemOptions?) -> ProcessResult,
})
