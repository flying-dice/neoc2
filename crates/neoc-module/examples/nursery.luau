--!strict
-- What scripts load, as `init.luau` of the package. The library cannot call Luau, so this joins what it has of its own and what it gets
-- from neoc.
local native = require("@self/native")
local neoc = native.neoc

-- Before anything starts: where a coroutine cannot wait, such as in a function for `table.sort`, nothing must be left that resumes it later.
local function check_can_wait()
	if not coroutine.isyieldable() then
		error("attempt to yield across metamethod/C-call boundary", 3)
	end
end

-- As `neoc.defer_self`, which lets those run whose turn it is already. As in Lute, that one queues the turn even where the coroutine cannot wait, and
-- the turn then disturbs what the coroutine waits for next. This checks first, so nothing is left.
local function yield()
	check_can_wait()
	neoc.defer(coroutine.running())
	-- What something else resumes it with meanwhile.
	return coroutine.yield()
end

-- Waits for a seedling. If the calling coroutine is closed meanwhile, the seedling is canceled, which else would grow for nobody.
--
-- The calls of the library are in a coroutine that no script can reach. The calling one only yields until `is_over`. So to resume it early changes
-- nothing, and once it is closed, the calls end without an error in it.
local function grow(name: string, milliseconds: number): string
	check_can_wait()
	local routine = coroutine.running()
	local seedling = native.start(name, milliseconds)
	local ticket = seedling:ticket()
	local is_over, is_ok, result = false, false, nil :: any
	neoc.spawn(function()
		repeat
			is_ok, result = pcall(native.wait, ticket)
			-- `wait` comes back soon, so this is soon after a close. `coroutine.finally` would be at once, but an error of a script that has
			-- called it no longer decides the exit status.
			if coroutine.status(routine) == "dead" then
				seedling:cancel()
				return
			end
		until result
		-- Two turns, one right after the other. If this set `is_over` itself, an early resume could end the wait before the turn that is meant
		-- for it, which would then disturb what the coroutine waits for next.
		neoc.defer(function()
			is_over = true
		end)
		neoc.defer(routine)
	end)
	repeat
		coroutine.yield()
	until is_over
	if not is_ok then
		error(result, 0)
	end
	return result
end

-- The callback runs here in Luau. So it can wait, and its errors are the script's.
local function grow_each(names: { string }, milliseconds: number, on_tree: (tree: string) -> ())
	for _, name in names do
		on_tree(grow(name, milliseconds))
	end
end

local function run_source(name: string, source: string, ...: any): ...any
	return neoc.load(neoc.compile(source), `={name}`)(...)
end

return table.freeze({
	spawn = neoc.spawn,
	defer = neoc.defer,
	delay = neoc.delay,
	wait = neoc.wait,
	resume = neoc.resume,
	defer_self = neoc.defer_self,
	yield = yield,
	grow = grow,
	grow_each = grow_each,
	tend = native.tend,
	run_source = run_source,
	parse = neoc.parse,
	parse_expr = neoc.parse_expr,
	create_span = neoc.create_span,
	-- As it is, so that a relative path starts at the file of the script. A function around it would make it start here.
	create_vm = neoc.create_vm,
	resolve_module = neoc.resolve_module,
	type_of_module = neoc.type_of_module,
})
