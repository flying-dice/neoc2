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

local is_loaded, module = pcall(require, path)
if not is_loaded then
	refuse(text_of(module), module)
	return
end
if type(module) ~= "table" then
	refuse(`{path}: a worker must return a table with functions`)
	return
end

local names, functions = {}, {}
for name, value in next, module do
	if type(value) == "function" then
		if type(name) ~= "string" then
			refuse(`{path}: a function of a worker needs a name, and the key of this one is a {type(name)}`)
			return
		end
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
