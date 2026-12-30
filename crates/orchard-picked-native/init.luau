--!strict
local native = require("@self/native")

local greetings = 0

-- Has the type of the `greeting` of `orchard`, which the native module leaves out. It counts, so that a test sees that it
-- runs once for each call.
local function greeting(name: string): string
	greetings += 1
	return `Welcome, {name}! You are guest {greetings}.`
end

-- A copy of the table, so that a loop over the module finds `greeting` too.
local copy = table.clone(native) :: any
copy.greeting = greeting

return copy :: typeof(native) & { greeting: typeof(greeting) }
