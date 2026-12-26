--!strict
-- `@lute/process`.
local lute = require("@rust/lute")
local program = require("@neoc/program")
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

local function refuse_type(place: number, caller: string, value: unknown): never
	error(`invalid argument #{place} to '{caller}' (string expected, got {typeof(value)})`, 0)
end

-- A text from inside a table, for which Lute's errors have the place -1. A number counts as its text.
local function to_text(value: unknown, caller: string, place: number?): string
	if type(value) == "number" then
		return tostring(value)
	elseif type(value) ~= "string" then
		refuse_type(place or -1, caller, value)
	end
	return value
end

-- As in Lute, an empty text is none.
local function to_optional_text(value: unknown, caller: string): string?
	return if value == nil or value == "" then nil else to_text(value, caller)
end

type NormalizedOptions = { cwd: string?, shell: string?, stdio: string, variables: { string } }

-- All variables of the new program, as they are now: each name, and behind it the value. Of two with one name, the later one counts.
local function read_environment(env: unknown, caller: string): { string }
	local names_and_values = environment.all()
	if type(env) == "table" then
		for name, value in env :: { [unknown]: unknown } do
			table.insert(names_and_values, to_text(name, caller))
			table.insert(names_and_values, to_text(value, caller))
		end
	elseif env ~= nil then
		error("process option 'env' must be a table", 0)
	end
	return names_and_values
end

-- What `run` and `system` have in common.
local function read_options(options: unknown, caller: string): NormalizedOptions
	if options ~= nil and type(options) ~= "table" then
		error("process options must be a table", 0)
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
		return environment.get(name)
	end,
	__newindex = function(_, name: string, value: string?)
		environment.set(name, value)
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
	cwd = process.current_directory,
	homedir = process.home_directory,
	execPath = process.executable_path,
	exit = function(code: number?): never
		return program.exit(if code == nil then 0 else code)
	end,
	run = function(command: { string }, options: ProcessRunOptions?): ProcessResult
		if type(command) ~= "table" then
			error("process.run expects a table of arguments as the first parameter", 0)
		end
		if #command == 0 then
			error("process.run requires a non-empty table of arguments", 0)
		end
		local name = to_text(command[1], "run")
		local arguments = {}
		for place = 2, #command do
			table.insert(arguments, to_text(command[place], "run"))
		end
		if name == "" then
			error("process.run requires a non-empty command as the first argument", 0)
		end
		local settings = read_options(options, "run")
		-- The program can write to the same place, after what this script has printed so far.
		program.flush_output()
		return to_process_result(process.run(name, arguments, settings.cwd, settings.variables, settings.stdio))
	end,
	system = function(command: string, options: ProcessSystemOptions?): ProcessResult
		local text = to_text(command, "system", 1)
		if text == "" then
			error("process.system requires a non-empty string as the command", 0)
		end
		local settings = read_options(options, "system")
		local shell = settings.shell or environment.shell()
		program.flush_output()
		return to_process_result(process.run_in_shell(text, shell, settings.cwd, settings.variables, settings.stdio))
	end,
})
