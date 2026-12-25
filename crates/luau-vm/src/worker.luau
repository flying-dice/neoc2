-- What a worker runs: it loads its module, and then answers calls until nobody can call it any more.

-- The functions that it calls could reach the globals of this script, and change or use them, but not its locals.
local path, ready, refuse, next_call, answer, fail, spawn = path, ready, refuse, next_call, answer, fail, spawn
local pcall, type, tostring, require, next = pcall, type, tostring, require, next
local finally, running = coroutine.finally, coroutine.running
table.clear(getfenv())

local function text_of(problem)
	local is_shown, text = pcall(tostring, problem)
	return if is_shown then text else "an error that cannot be shown"
end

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
		fail(call, text_of(...), (...))
	end
end

local function run(call, called, ...)
	-- Only the first answer counts, so this is for a call that closes its own coroutine.
	finally(running(), function()
		fail(call, "the call was cancelled")
	end)
	reply(call, pcall(called, ...))
end

local collections = 0

-- `next_call` returns `false` after a collection, and nothing at the end.
local function start(call, place, ...)
	if call then
		collections = 0
		spawn(run, call, functions[place], ...)
	else
		collections += 1
	end
	return call ~= nil
end

while start(next_call(collections)) do
end
