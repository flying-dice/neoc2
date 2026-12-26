-- What a VM from `vm.create` runs: it loads the module, and then runs each call in a coroutine of its own.

-- Set by `child.rs`. The module could change them there.
local path, ready, refuse, next_call, arguments_of, answer, fail, spawn = path, ready, refuse, next_call, arguments_of, answer, fail, spawn
local pcall = pcall

-- The errors have Lute's words. No function is running here, so what comes after `stacktrace` is always empty.
local is_loaded, module = pcall(require, path)
local names, functions = {}, {}
if is_loaded and type(module) == "table" then
	for name, value in next, module do
		if type(name) == "string" and type(value) == "function" then
			table.insert(names, name)
			table.insert(functions, value)
		end
	end
	ready(names)
elseif is_loaded then
	refuse(`Module {path} did not return a table`)
elseif type(module) == "string" then
	refuse(`Failed to spawn, target module error: {module}\nstacktrace:\n`)
else
	refuse(`Failed to require {path}`)
end

local function call_and_answer(call, called)
	answer(call, called(arguments_of(call)))
end

local function run(call, called)
	local is_ok, problem = pcall(call_and_answer, call, called)
	if not is_ok then
		fail(call, problem)
	end
end

-- Until the other VM lets go of this one, which stops the script here, also if it was refused and the module has left something running.
while true do
	local call, place = next_call()
	spawn(run, call, functions[place])
end
