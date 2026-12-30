--!strict
-- What scripts load, as `init.luau` of the package. The library cannot call Luau, so this joins its calls.
local native = require("@self/native")

-- Before anything starts: where a coroutine cannot wait, such as in a function for `table.sort`, nothing must be left that resumes it later.
local function check_can_wait()
	if not coroutine.isyieldable() then
		error("attempt to yield across metamethod/C-call boundary", 3)
	end
end

-- Polls a call on the thread of the script, which the library needs, and waits on another one in between, so the others go on. If the calling
-- coroutine is closed meanwhile, the call is canceled, whose future else would stand still until the collector comes.
--
-- As in `nursery.luau`, this is in a coroutine that no script can reach. So to resume the calling one early changes nothing.
local function finish(call: native.Opening | native.Gathering | native.Closing): any
	local routine = coroutine.running()
	local ticket = (call :: any):ticket()
	local is_over, is_ok, result = false, false, nil :: any
	native.spawn(function()
		while true do
			is_ok, result = pcall((call :: any).poll, call)
			if not is_ok or result then
				break
			end
			-- It fails if the system has no thread for it.
			local has_waited, problem = pcall(native.wait, ticket)
			local is_closed = coroutine.status(routine) == "dead"
			if is_closed or not has_waited then
				(call :: any):cancel()
			end
			if is_closed then
				return
			end
			if not has_waited then
				is_ok, result = false, problem
				break
			end
		end
		-- Two turns, one right after the other, so that an early resume cannot end the wait before the turn that is meant for it.
		native.defer(function()
			is_over = true
		end)
		native.defer(routine)
	end)
	repeat
		coroutine.yield()
	until is_over
	if not is_ok then
		error(result, 0)
	end
	return result
end

local Hive = {}
Hive.__index = Hive

export type Hive = typeof(setmetatable({} :: { native: native.Hive }, Hive))

-- `self` holds the native hive for the whole wait, so the collector cannot close it meanwhile.
function Hive.gather(self: Hive, ticks: number): string
	check_can_wait()
	return finish(self.native:gather(ticks))
end

function Hive.close(self: Hive)
	check_can_wait()
	finish(self.native:close())
end

return table.freeze({
	open = function(name: string): Hive
		check_can_wait()
		return setmetatable({ native = finish(native.open(name)) }, Hive)
	end,
})
