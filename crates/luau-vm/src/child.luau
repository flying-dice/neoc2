-- What a VM from `vm.create` runs: it loads the module, and then runs each call in a coroutine of its own.
-- `child.rs` sets the globals that are not Luau's. The module has globals of its own, so it cannot reach them.

local function run()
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
			-- The order is that of the stack of `run_call` in `child.rs`: `answer_call` and `copy_arguments` each stand before what they are called with.
			spawn(run_call, answer_call, call, functions[place], copy_arguments, call)
		elseif call == false then
			break
		end
	end
end

local is_ok, problem = pcall(run)
if not is_ok then
	give_up(problem)
end
