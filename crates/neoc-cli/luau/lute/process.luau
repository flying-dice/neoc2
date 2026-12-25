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

-- A text from inside a table, for which Lute's errors have the place -1. A number counts as its text.
local function text(value: unknown, caller: string): string
	if type(value) == "number" then
		return tostring(value)
	elseif type(value) ~= "string" then
		error(`invalid argument #-1 to '{caller}' (string expected, got {typeof(value)})`, 0)
	end
	return value
end

local function optional_text(value: unknown, caller: string): string?
	return if value == nil then nil else text(value, caller)
end

type Options = { cwd: string?, stdio: string, env: { string } }

-- What `run` and `system` have in common.
local function read_options(options: unknown, caller: string): Options
	if options == nil then
		return { stdio = "default", env = {} }
	elseif type(options) ~= "table" then
		error("process options must be a table", 0)
	end
	local given = options :: { [string]: unknown }
	local cwd = optional_text(given.cwd, caller)
	local stdio = optional_text(given.stdio, caller)
	local env = {}
	if type(given.env) == "table" then
		for name, value in given.env :: { [unknown]: unknown } do
			table.insert(env, text(name, caller))
			table.insert(env, text(value, caller))
		end
	elseif given.env ~= nil then
		error("process option 'env' must be a table", 0)
	end
	return { cwd = cwd, stdio = stdio or "default", env = env }
end

local function result(status: number?, signal: number?, stdout: string, stderr: string): ProcessResult
	return {
		ok = status == 0,
		-- For a program that a signal has ended, Lute has 0 here.
		exitcode = status or 0,
		signal = if signal then tostring(signal) else nil,
		stdout = stdout,
		stderr = stderr,
	}
end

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
		local parts = {}
		for place = 1, #command do
			parts[place] = text(command[place], "run")
		end
		local name = table.remove(parts, 1)
		if name == nil then
			error("process.run requires a non-empty table of arguments", 0)
		elseif name == "" then
			error("process.run requires a non-empty command as the first argument", 0)
		end
		local settings = read_options(options, "run")
		-- The program can write to the same place, after what this script has printed so far.
		program.flush_output()
		return result(process.run(name, parts, settings.cwd, settings.env, settings.stdio))
	end,
	system = function(command: string, options: ProcessSystemOptions?): ProcessResult
		if type(command) ~= "string" then
			error(`invalid argument #1 to 'system' (string expected, got {typeof(command)})`, 0)
		elseif command == "" then
			error("process.system requires a non-empty string as the command", 0)
		end
		local settings = read_options(options, "system")
		local shell = if options then optional_text(options.system, "system") else nil
		program.flush_output()
		return result(process.run_in_shell(command, shell, settings.cwd, settings.env, settings.stdio))
	end,
})
