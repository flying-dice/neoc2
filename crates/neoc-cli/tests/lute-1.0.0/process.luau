-- Prints what programs give and what `@lute/process` and `@lute/io` say about wrong arguments, a line for each. `process-expected.txt` is what
-- Lute 1.0.0 printed, `process-differences.txt` where neoc differs, and `lute_reference.rs` compares. To make `process-expected.txt` again, with
-- Lute 1.0.0 for Linux on x86-64:
--   lute process.luau >process-expected.txt
-- What a program with nothing to read does is not here: Lute 1.0.0 lets it wait for ever. Feature 013 has it.
local io = require("@lute/io")
local process = require("@lute/process")
local task = require("@lute/task")

local function shown(value: unknown): string
	if type(value) == "table" then
		local fields = {}
		for name, field in value :: { [string]: unknown } do
			table.insert(fields, `{name}={shown(field)}`)
		end
		table.sort(fields)
		return `\{{table.concat(fields, " ")}\}`
	end
	-- Lute has a `./` before the name of the script.
	local text = string.format("%q", (string.gsub(tostring(value), "%./process%.luau", "process.luau")))
	text = string.gsub(text, "[\128-\255]", function(byte)
		return `\\{string.byte(byte)}`
	end)
	return if #text > 200 then `{#text} bytes` else (string.gsub(text, "\\\n", "\\n"))
end

local function show(name: string, action: (...any) -> ...any, ...: any)
	print(`{name} => {shown({ pcall(action, ...) })}`)
end

local function sh(command: string, options: any?): any
	return process.run({ "/bin/sh", "-c", command }, options)
end

-- A shell runs a script without a first line that names one. This is before anything changes the environment, because Rust starts programs in
-- another way then.
local made = process.run({ "mktemp", "-d" })
assert(made.ok, made.stderr)
local folder = string.gsub(made.stdout, "\n$", "")
local path = `{folder}:{process.env.PATH}`
local in_folder = { cwd = folder }
assert(sh([[echo 'echo "$1"; exit 7' >script && chmod +x script && echo pears >no_script]], in_folder).ok)
show("script", process.run, { `{folder}/script`, "pears" })
show("script with a variable", process.run, { `{folder}/script`, "pears" }, { env = { NAME = "value" } })
show("script in a folder", process.run, { "./script", "pears" }, in_folder)
show("script in the PATH", process.run, { "script", "pears" }, { env = { PATH = path } })
show("no script", process.run, { `{folder}/no_script` })
process.run({ "rm", `{folder}/script`, `{folder}/no_script` })
process.run({ "rmdir", folder })

process.env.SHELL = "/bin/sh"

for _, command in {
	"true",
	"exit 41",
	"exit 300",
	"kill -9 $$",
	"kill -15 $$",
	"echo out; echo err >&2",
	"printf 'a\\r\\nb\\r\\r\\nc\\r'",
	"printf 'a\\0b'",
	"printf '\\377'",
	"head -c 3000000 /dev/zero",
	"sleep 5 & echo done",
} do
	show(`sh({command})`, sh, command)
	show(`system({command})`, process.system, command, { system = "/bin/sh" })
end

for _, stdio in { "default", "none", "", "default\0x" } do
	show(`stdio {shown(stdio)}`, sh, "echo pears", { stdio = stdio })
end
for _, stdio in { "pears", "Default", string.rep("x", 2000), 5, {}, false } :: { any } do
	show(`stdio {shown(stdio)}`, sh, "echo pears", { stdio = stdio })
end

for _, cwd in { "/", "", "/\0x", "/no such folder", "/etc/passwd", 5, {} } :: { any } do
	show(`cwd {shown(cwd)}`, sh, '[ "$(pwd)" = / ] && echo root || echo here', { cwd = cwd })
end

for name, env in
	{
		a_number = { PEARS = 5 },
		a_table = { PEARS = {} },
		a_text = "PEARS=5",
		an_empty_name = { [""] = "5" },
		another_path = { PATH = "/no such folder", PEARS = "5" },
		no_text_as_name = { [true] = "5" },
		none = {},
		numbers_as_names = { "5" },
		what_a_loop_gives = setmetatable({}, {
			__iter = function()
				return next, { PEARS = "5" }
			end,
		}),
		with_a_zero_byte = { ["PEARS\0"] = "5\0 kg" },
	} :: { [string]: any }
do
	show(`env {name}`, sh, "echo $PEARS", { env = env })
end
show("the order of the environment", function()
	local listed = process.run({ "/usr/bin/env" }, { env = { NEOC_B = "1", NEOC_A = "2" } }).stdout
	return string.match(listed, "NEOC_A=2\nNEOC_B=1\n")
end)

for name, command in
	{
		a_file_that_is_no_program = { "/etc/passwd" },
		a_folder = { "/etc" },
		a_missing_program = { "no such program" },
		a_missing_path = { "./no such program" },
		a_number = { "/bin/echo", 5, 1.5 },
		a_zero_byte = { "/bin/echo", "pears\0plums" },
		an_empty_argument = { "/bin/echo", "", "x" },
		an_empty_name = { "" },
		empty = {},
		no_text = { {} },
		no_text_behind_a_program = { "/bin/echo", {} },
		of_a_metatable = setmetatable({}, {
			__index = function()
				return "/bin/echo"
			end,
			__len = function()
				return 1
			end,
		}),
		too_long = { "/bin/echo", string.rep("x", 200000) },
	} :: { [string]: any }
do
	show(`run {name}`, process.run, command)
end
show("run()", process.run)
show("run(5)", process.run, 5)
show("run with options that are no table", process.run, { "/bin/echo" }, 5)
show("system()", process.system)
show("system(nil)", process.system, nil)
show('system("")', process.system, "")
show("system(5)", function()
	return process.system(5 :: any).exitcode
end)
for _, shell in { "no such shell", "", {}, "/bin/echo" } :: { any } do
	show(`system with the shell {shown(shell)}`, process.system, "echo pears", { system = shell })
end

local env = process.env :: any
for name, change in
	{
		a_long_value = function()
			env.PEARS = string.rep("x", 5000)
			return #env.PEARS
		end,
		a_name_with_an_equals_sign = function()
			env["A=B"] = "1"
		end,
		a_number = function()
			env[5] = 6
			return env["5"]
		end,
		a_program_sees_it = function()
			env.PEARS = "3"
			local before = sh("echo $PEARS").stdout
			env.PEARS = nil
			return before, sh("echo $PEARS").stdout
		end,
		a_shell_with_a_long_path = function()
			env.SHELL = `{string.rep("/", 1030)}bin/false`
			local result = process.system("echo pears")
			env.SHELL = "/bin/sh"
			return result
		end,
		an_empty_name = function()
			env[""] = "1"
		end,
		an_empty_shell = function()
			env.SHELL = ""
			local ok, problem = pcall(process.system, "echo pears")
			env.SHELL = "/bin/sh"
			return ok, problem
		end,
		no_text = function()
			env.PEARS = {}
		end,
		no_text_as_name = function()
			return env[{}]
		end,
		no_text_as_new_name = function()
			env[{}] = "1"
		end,
		nothing_there = function()
			return env.NO_SUCH_VARIABLE, env[""]
		end,
	}
do
	show(`process.env {name}`, change)
end
show("exit({})", process.exit, {})
show('exit("pears")', process.exit, "pears")
show("write()", io.write)
show("write(pears, nil)", io.write, "pears", nil)
show("write({})", io.write, {})

-- What runs before what.
task.spawn(function()
	pcall(process.run, { "no such program" })
	print("a program that does not start holds up nobody")
end)
print("after the start of a missing program")
task.spawn(function()
	sh("true")
	print("a program has ended")
end)
print("after the start of a program")
task.spawn(function()
	io.write("")
	print("nothing was written")
end)
print("after writing nothing")
print("arguments", ...)
