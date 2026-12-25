-- What a worker runs: it loads its module, and then answers calls until nobody can call it any more.
local is_loaded, module = pcall(require, path)
if is_loaded and type(module) ~= "table" then
	is_loaded, module = false, `{path}: a worker must return a table with functions`
end
if not is_loaded then
	refuse(tostring(module))
	return
end

local names, functions = {}, {}
for name, value in next, module do
	if type(name) == "string" and type(value) == "function" then
		table.insert(names, name)
		table.insert(functions, value)
	end
end
ready(names)

local function reply(call, is_ok, ...)
	if is_ok then
		answer(call, ...)
	else
		local problem = ...
		local text = tostring(problem)
		-- Some errors cannot be copied, such as one with a function in it.
		if not pcall(fail, call, text, problem) then
			fail(call, text)
		end
	end
end

local function run(call, called, ...)
	-- Only the first answer counts, so this is for a call that closes its own coroutine.
	coroutine.finally(coroutine.running(), function()
		fail(call, "the call was cancelled")
	end)
	local is_sent, problem = pcall(reply, call, pcall(called, ...))
	if not is_sent then
		fail(call, tostring(problem))
	end
end

local function start(call, place, ...)
	if call then
		-- Not `coroutine.wrap`, which cannot run what a coroutine leaves for its end.
		coroutine.resume(coroutine.create(run), call, functions[place], ...)
	end
	return call
end

while start(next_call()) do
end
