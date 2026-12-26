-- What a VM from `vm.create` runs: it loads the module, and then runs each call in a coroutine of its own.

-- Set by `child.rs`. The module could change or use them, so they do not stay there.
local path, ready, refuse, next_call, run_call, text_of, spawn = path, ready, refuse, next_call, run_call, text_of, spawn
local pcall, require, type, next, table = pcall, require, type, next, table
table.clear(globals)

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

-- Until nothing can call this any more, which is at once if it was refused. What still runs then goes on to its end.
while true do
	local call, place = next_call()
	if call then
		spawn(run_call, call, functions[place])
	elseif call == false then
		break
	end
end
