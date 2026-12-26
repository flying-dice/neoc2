-- What a VM from `vm.create` runs: it loads the module, and then runs each call in a coroutine of its own.

-- Set by `child.rs`. The module could change or use them, so they do not stay there.
local path, ready, refuse, next_call, arguments_of, answer, fail, text_of, spawn = path, ready, refuse, next_call, arguments_of, answer, fail, text_of, spawn
local pcall, require, type, next, table = pcall, require, type, next, table
table.clear(getfenv())

-- The errors have Lute's words. No function is running here, so what comes after `stacktrace` is always empty.
local is_loaded, module_or_problem = pcall(require, path)
local names, functions = {}, {}
if is_loaded and type(module_or_problem) == "table" then
	for name, value in next, module_or_problem do
		if type(name) == "string" and type(value) == "function" then
			table.insert(names, name)
			table.insert(functions, value)
		end
	end
	ready(names)
elseif is_loaded then
	refuse(`Module {path} did not return a table`)
else
	local problem = text_of(module_or_problem)
	refuse(if problem then `Failed to spawn, target module error: {problem}\nstacktrace:\n` else `Failed to require {path}`)
end

local function reply(call, is_ok, ...)
	if is_ok then
		answer(call, ...)
	else
		fail(call, text_of((...)) or "cross-VM call failed")
	end
end

local function call_and_reply(call, called)
	-- `pcall` calls it, so that no error has a line of this file, which has the name of another.
	reply(call, pcall(called, arguments_of(call)))
end

local function run(call, called)
	-- Results that cannot be copied are an error too, and more values than there is room for.
	local is_ok, problem = pcall(call_and_reply, call, called)
	if not is_ok then
		reply(call, false, problem)
	end
end

-- Until the other VM lets go of this one, which stops the script here, also if it was refused and the module has left something running.
while true do
	local call, place = next_call()
	spawn(run, call, functions[place])
end
