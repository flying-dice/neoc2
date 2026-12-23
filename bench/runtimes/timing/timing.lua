
-- os.clock is CPU time in Lua and LuaJIT, which have no finer clock, and elapsed time in the Luau runtimes. Each program here
-- is one thread that does not wait, so the two are comparable.
local times, result = {}, nil
for r = 1, @REPEATS@ do
	local begin = os.clock()
	local value = work()
	times[r] = os.clock() - begin
	assert(result == nil or result == value, "result changed")
	result = value
end
print(result)
local later = {}
for r = math.floor(#times / 2) + 1, #times do
	later[#later + 1] = times[r]
end
table.sort(later)
local middle = (later[math.floor((#later + 1) / 2)] + later[math.floor(#later / 2) + 1]) / 2
print(string.format("ns %.0f", middle * 1e9))
