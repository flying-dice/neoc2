-- What a VM from `vm.create` runs: it loads the module, and then runs each call in a coroutine of its own.
-- `child.rs` sets the globals that are not Luau's. The module has globals of its own, so it cannot reach them.

-- Not in the loop of `run`, whose stack would keep the coroutine while it waits for the next call.
local function start(call, called)
	-- The order is that of the stack of `run_call` in `child.rs`: `answer_call` and `copy_arguments` each stand before what they are called with.
	local running = spawn(run_call, answer_call, call, called, copy_arguments, call)
	if coroutine.status(running) == "suspended" then
		-- Something here can close it before its function has ended.
		coroutine.finally(running, function()
			let_go(call)
		end)
	end
end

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

	-- Until nothing can call this any more. What still runs then goes on to its end. If the module was refused that is at once, and `refuse` has dropped all that it had started.
	while true do
		local call, place = next_call()
		if not call then
			break
		end
		start(call, functions[place])
	end
end

local is_ok, problem = pcall(run)
if not is_ok then
	give_up(problem)
end
