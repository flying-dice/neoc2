-- Prints what `@lute/time` gives, a line for each expression. `time.txt` is what Lute 1.0.0 printed, `time-differences.txt` where neoc
-- differs, and `lute_reference.rs` compares. No line depends on the clock. To make `time.txt` again, with Lute 1.0.0 for Linux on x86-64:
--   lute time.luau >time.txt
local crypto = require("@lute/crypto")
local fs = require("@lute/fs")
local task = require("@lute/task")
local time = require("@lute/time")

local duration: any = time.duration

local function shown(value: any): string
	if typeof(value) == "duration" then
		return `duration {value}, {value:subsecnanos()} ns`
	elseif type(value) == "number" then
		return string.format("%.17g", value)
	elseif ({ userdata = true, table = true, ["function"] = true, buffer = true } :: any)[type(value)] then
		return typeof(value)
	end
	return tostring(value)
end

local function show(expression: string, f: (...any) -> ...any, ...: any)
	local results = table.pack(pcall(f, ...))
	local texts = {}
	for index = 2, results.n do
		-- Lute says "./time.luau" for the script, and neoc "time.luau".
		table.insert(texts, (string.gsub(shown(results[index]), "^%./", "")))
	end
	print(`{expression} => {if results[1] then "" else "error: "}{table.concat(texts, ", ")}`)
end

local UNITS = { "nanoseconds", "microseconds", "milliseconds", "seconds", "minutes", "hours", "days", "weeks" }
local READINGS = {
	"toNanoseconds", "toMicroseconds", "toMilliseconds", "toSeconds", "toMinutes", "toHours", "toDays", "toWeeks",
	"subsecnanos", "subsecmicros", "subsecmillis",
}

local function show_readings(name: string, value: any)
	for _, reading in READINGS do
		show(`({name}):{reading}()`, function()
			return value[reading](value)
		end)
	end
end

-- Below, at and above each limit.
local LIMITS = {
	nanoseconds = { 999999999, 1000000000, 1000000001, 2147483646, 2147483647, 2147483648 },
	microseconds = { 999999, 999999.9999, 1000000, 1000000.0001, 1000001, 9223372036854774784e6, 9223372036854775808e6 },
	milliseconds = { 999, 999.999999, 1000, 1001, 9223372036854.7, 9223372036855, 18446744073709.5, 18446744073710 },
	seconds = { 0.999999999, 1.000000001, 2 ^ 53 - 1, 2 ^ 53, 2 ^ 53 + 2, 9223372036854774784, 9223372036854775808 },
	minutes = { 1 / 60, 153722867280912896, 153722867280912932 },
	hours = { 1 / 3600, 2562047788015215, 2562047788015216 },
	days = { 1 / 86400, 106751991167300, 106751991167301 },
	weeks = { 1 / 604800, 15250284452471, 15250284452472 },
}
for _, unit in UNITS do
	for _, count in { 0, -0, 0.3, 0.9999999, 1, 1.5, 7.123456789, 1234.5678, -0.1, -1, -math.huge, 0 / 0 } do
		show(`{unit}({count})`, duration[unit], count)
	end
	for _, count in LIMITS[unit] do
		show(`{unit}({string.format("%.17g", count)})`, duration[unit], count)
	end
	show_readings(`{unit}(12345.678)`, duration[unit](12345.678))
end
-- Both sides of what fits in the integer that Lute reads each one into.
for _, seconds in { 9223372036, 9223372037, 86400 * 2147483647, 86400 * 2147483648, 604800 * 2147483647, 604800 * 2147483648 } do
	show_readings(`seconds({string.format("%.17g", seconds)})`, duration.seconds(seconds))
end
for _, seconds in { 0, 1.9, 2147483647, -0.5, -1 } do
	for _, nanoseconds in { 0, 0.9, 999999999, 1000000000, 2147483647, -0.5, -1 } do
		show(`create({seconds}, {nanoseconds})`, duration.create, seconds, nanoseconds)
	end
end
show("create(2147483648, 0)", duration.create, 2147483648, 0)
show("create(0, 2147483648)", duration.create, 0, 2147483648)

-- Wrong arguments, and values of other modules.
local now = time.now()
local ARGUMENTS_OF_ANY_TYPE = {
	{ "nil", nil },
	{ "'5'", "5" },
	{ "2", 2 },
	{ "{}", {} },
	{ "newproxy(true)", newproxy(true) },
	{ "a duration", duration.seconds(3) },
	{ "an instant", now },
	{ "md5", crypto.hash.md5 },
	{ "a file's time", fs.stat("time.luau").modified },
} :: { { any } }
local OPERATORS: { [string]: (any, any) -> any } = {
	["+"] = function(a, b) return a + b end,
	["-"] = function(a, b) return a - b end,
	["*"] = function(a, b) return a * b end,
	["/"] = function(a, b) return a / b end,
	["//"] = function(a, b) return a // b end,
	["%"] = function(a, b) return a % b end,
	["^"] = function(a, b) return a ^ b end,
	[".."] = function(a, b) return a .. b end,
	["=="] = function(a, b) return a == b end,
	["<"] = function(a, b) return a < b end,
	["<="] = function(a, b) return a <= b end,
}
local ORDER = { "+", "-", "*", "/", "//", "%", "^", "..", "==", "<", "<=" }
for _, one in ARGUMENTS_OF_ANY_TYPE do
	local name, value = one[1], one[2]
	local is_clock = name == "an instant" or name == "a file's time"
	for _, unit in UNITS do
		show(`{unit}({name})`, duration[unit], value)
	end
	show(`create({name}, 1)`, duration.create, value, 1)
	show(`create(1, {name})`, duration.create, 1, value)
	if name ~= "an instant" then
		show(`since({name})`, time.since, value)
		show(`elapsed({name})`, (now :: any).elapsed, value)
	end
	if name ~= "a file's time" then
		show(`toSeconds({name})`, duration.seconds(1).toSeconds, value)
	end
	for _, operator in ORDER do
		if not is_clock then
			show(`3 s {operator} {name}`, OPERATORS[operator], duration.seconds(3), value)
			show(`{name} {operator} 3 s`, OPERATORS[operator], value, duration.seconds(3))
		end
		if name ~= "a file's time" then
			show(`now {operator} {name}`, OPERATORS[operator], now, value)
			show(`{name} {operator} now`, OPERATORS[operator], value, now)
		end
	end
	if name == "newproxy(true)" or name == "md5" or name == "an instant" then
		show(`task.delay({name}, print)`, task.delay, value, print)
	end
	show(`digest(md5, {name})`, crypto.digest, crypto.hash.md5, value)
	show(`digest({name}, 'text')`, crypto.digest, value, "text")
end
for _, unit in UNITS do
	show(`{unit}()`, duration[unit])
end
show("create()", duration.create)
show("create(1)", duration.create, 1)
show("since()", time.since)

-- What a script sees of the values.
show("typeof(1 s)", function() return typeof(duration.seconds(1)), type(duration.seconds(1)) end)
show("typeof(now)", function() return typeof(now), type(now) end)
show("getmetatable(1 s)", function() return getmetatable(duration.seconds(1)) end)
show("getmetatable(now)", function() return getmetatable(now :: any) end)
show("(1 s).other", function() return duration.seconds(1).other end)
show("(1 s).other = 1", function() duration.seconds(1).other = 1 end)
show("now.other = 1", function() (now :: any).other = 1 end)
show("#(1 s)", function() return #duration.seconds(1) end)
show("-(1 s)", function() return -duration.seconds(1) end)
show("(1 s)()", function() return duration.seconds(1)() end)
show("1 s as a key", function() return ({ [duration.seconds(1)] = 1 })[duration.seconds(1)] end)
show("table.isfrozen(time)", function() return table.isfrozen(time), table.isfrozen(duration) end)

-- Pairs around each limit, in both orders.
local DURATIONS_AT_LIMITS = {
	{ "0 s", duration.seconds(0) },
	{ "1 ns", duration.nanoseconds(1) },
	{ "999999999 ns", duration.nanoseconds(999999999) },
	{ "1000000 us", duration.microseconds(1000000) },
	{ "1 s", duration.seconds(1) },
	{ "2.5 s", duration.seconds(2.5) },
	{ "2^53 s", duration.seconds(2 ^ 53) },
	{ "2^53 + 0.5 s", duration.seconds(2 ^ 53) + duration.seconds(0.5) },
	{ "2^62 s", duration.seconds(2 ^ 62) },
} :: { { any } }
for _, one in DURATIONS_AT_LIMITS do
	for _, other in DURATIONS_AT_LIMITS do
		for _, operator in { "+", "-", "==", "<", "<=" } do
			show(`{one[1]} {operator} {other[1]}`, OPERATORS[operator], one[2], other[2])
		end
	end
end
for _, one in DURATIONS_AT_LIMITS do
	-- With longer ones, C++ defines none of these results. One of them is below.
	if one[2] > duration.seconds(1000000) then continue end
	for _, factor in { 0, -0, 1, 0.1, 1.5, 3, 1e-9, 1e9, -1, -1e300 } do
		show(`{one[1]} * {factor}`, OPERATORS["*"], one[2], factor)
		show(`{one[1]} / {factor}`, OPERATORS["/"], one[2], factor)
	end
end
for _, factor in { math.huge, -math.huge, 0 / 0, 9223372036.8547, 9223372036.8549 } do
	show(`1 s * {factor}`, OPERATORS["*"], duration.seconds(1), factor)
	show(`1 s / {factor}`, OPERATORS["/"], duration.seconds(1), factor)
end
show("9223372036 s * 1", OPERATORS["*"], duration.seconds(9223372036), 1)
show("9223372037 s * 1", OPERATORS["*"], duration.seconds(9223372037), 1)

-- Below 0, which a wrapped `uint64_t` gives, and with a whole second of nanoseconds, which `microseconds` gives.
local wrapped, whole = duration.milliseconds(1e13), duration.microseconds(1000000)
show("wrapped", function() return wrapped end)
show_readings("wrapped", wrapped)
show("wrapped - whole", OPERATORS["-"], wrapped, whole)
show("whole - wrapped", OPERATORS["-"], whole, wrapped)
show("wrapped + whole", OPERATORS["+"], wrapped, whole)
show("whole - wrapped + whole", function() return whole - wrapped + whole end)
show("whole - wrapped - wrapped", function() return whole - wrapped - wrapped end)
show("whole + whole", OPERATORS["+"], whole, whole)
show("wrapped * -1e-9", OPERATORS["*"], wrapped, -1e-9)

-- Long chains, where each step takes the result of the one before.
local state = 21
local function random(limit: number): number
	state = (state * 48271) % 2147483647
	return state % limit
end
for chain = 1, 6 do
	local value = duration.create(random(100), random(1000000000))
	local steps = {}
	for _ = 1, 30 do
		local kind = random(4)
		local count = random(100000) / 1000
		if kind == 0 then
			value += duration.seconds(count)
			table.insert(steps, `+{count}`)
		elseif kind == 1 then
			value -= duration.milliseconds(count * 100)
			table.insert(steps, `-{count / 10}`)
		elseif kind == 2 then
			value *= count / 50
			table.insert(steps, `*{count / 50}`)
		else
			value /= (count + 1) / 50
			table.insert(steps, `/{(count + 1) / 50}`)
		end
		if value > duration.seconds(1000000) then
			value = duration.create(random(100), random(1000000000))
			table.insert(steps, "new")
		end
		table.insert(steps, `= {value};`)
	end
	print(`chain {chain}: {table.concat(steps, " ")}`)
end
