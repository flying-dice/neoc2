-- What a worker runs: it loads its module, and then answers calls until nobody can call it any more.

-- The functions that it calls could reach the globals of this script, and change or use them, but not its locals.
local path, ready, refuse, next_call, answer, fail, spawn = path, ready, refuse, next_call, answer, fail, spawn
local pcall, type, require, next = pcall, type, require, next
local finally, running = coroutine.finally, coroutine.running
table.clear(getfenv())

-- The words of Lute, whose stack is always empty here.
local is_loaded, module = pcall(require, path)
if not is_loaded then
	local problem = if type(module) == "string" then module else "unknown error while running module"
	refuse(`Failed to spawn, target module error: {problem}\nstacktrace:\n`)
	return
end
if type(module) ~= "table" then
	refuse(`Module {path} did not return a table`)
	return
end

local names, functions = {}, {}
for name, value in next, module do
	if type(name) == "string" and type(value) == "function" then
		names[#names + 1] = name
		functions[#functions + 1] = value
	end
end
ready(names)

local function reply(call, is_ok, ...)
	if is_ok then
		answer(call, ...)
	else
		fail(call, (...))
	end
end

local function run(call, module_function, ...)
	-- For a call that closes its own coroutine.
	local is_answered = false
	finally(running(), function()
		if not is_answered then
			fail(call, "the call was cancelled")
		end
	end)
	reply(call, pcall(module_function, ...))
	is_answered = true
end

-- How often the worker has collected garbage since its last call. The more often, the longer `next_call` waits until the next time.
local collections = 0

-- Takes what `next_call` returns: a call, which this starts, `false` after a collection, or nothing at the end. Returns whether to take
-- another one.
local function handle_next(call, place, ...)
	if call then
		collections = 0
		spawn(run, call, functions[place], ...)
	else
		collections += 1
	end
	return call ~= nil
end

while handle_next(next_call(collections)) do
end
