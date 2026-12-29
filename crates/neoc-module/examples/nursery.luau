--!strict
-- What scripts load, as `init.luau` of the package. The library cannot call Luau, so this joins what it has of its own and what it gets
-- from neoc.
local native = require("@self/native")
local neoc = native.neoc

-- As `task.deferSelf` of Lute: lets those run whose turn it is already.
local function yield()
	neoc.defer(coroutine.running())
	-- What something else resumes it with meanwhile.
	return coroutine.yield()
end

-- The ticket that each coroutine waits for, or false. A coroutine that is there has its finalizer.
local waiting: { [thread]: string | false } = setmetatable({}, { __mode = "k" }) :: any

-- Waits for a seedling. If the calling coroutine is closed meanwhile, the seedling is canceled, which else would grow for nobody.
local function grow(name: string, milliseconds: number): string
	local routine = coroutine.running()
	-- Only one for each coroutine, because they are all kept until it ends.
	if waiting[routine] == nil then
		coroutine.finally(routine, function()
			local ticket = waiting[routine]
			if ticket then
				native.cancel(ticket)
			end
		end)
		waiting[routine] = false
	end
	local ticket = native.start(name, milliseconds)
	waiting[routine] = ticket
	while true do
		local is_ok, tree = pcall(native.wait, ticket)
		if not is_ok then
			waiting[routine] = false
			native.cancel(ticket)
			error(tree, 0)
		elseif tree then
			waiting[routine] = false
			return tree
		end
	end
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
	yield = yield,
	grow = grow,
	grow_each = grow_each,
	run_source = run_source,
	-- As it is, so that a relative path starts at the file of the script. A function around it would make it start here.
	create_vm = neoc.create_vm,
	resolve_module = neoc.resolve_module,
	type_of_module = neoc.type_of_module,
})
