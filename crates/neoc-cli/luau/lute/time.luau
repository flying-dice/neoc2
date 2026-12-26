--!strict
-- `@lute/time`, with the results of Lute 1.0.0. It differs in these points:
--
-- - What Lute has no result for, or one that is no duration, is an error. That is so for a division by 0, and for more than 292 years
--   in nanoseconds. But numbers above 2^31 are taken as they are where Lute only has room for an `int`. A division by -0 gives 0, as any
--   other result below 0 does.
-- - The time between two instants is exact to the nanosecond. Lute rounds it to 7 digits.
local time = require("@rust/lute").time
local spans = require("@neoc/time")

local NANOSECONDS_PER_SECOND = 1_000_000_000
local NANOSECONDS_PER_MICROSECOND = 1_000
local NANOSECONDS_PER_MILLISECOND = 1_000_000
local MICROSECONDS_PER_SECOND = 1_000_000
local MILLISECONDS_PER_SECOND = 1_000
local SECONDS_PER_MINUTE = 60
local SECONDS_PER_HOUR = 60 * SECONDS_PER_MINUTE
local SECONDS_PER_DAY = 24 * SECONDS_PER_HOUR
local SECONDS_PER_WEEK = 7 * SECONDS_PER_DAY

export type Duration = setmetatable<{}, {
	read __index: {
		read toNanoseconds: (self: Duration) -> number,
		read toMicroseconds: (self: Duration) -> number,
		read toMilliseconds: (self: Duration) -> number,
		read toSeconds: (self: Duration) -> number,
		read toMinutes: (self: Duration) -> number,
		read toHours: (self: Duration) -> number,
		read toDays: (self: Duration) -> number,
		read toWeeks: (self: Duration) -> number,
		read subsecnanos: (self: Duration) -> number,
		read subsecmicros: (self: Duration) -> number,
		read subsecmillis: (self: Duration) -> number,
	},
	read __add: (Duration, Duration) -> Duration,
	read __sub: (Duration, Duration) -> Duration,
	read __mul: (Duration, number) -> Duration,
	read __div: (Duration, number) -> Duration,
	read __eq: (Duration, Duration) -> boolean,
	read __lt: (Duration, Duration) -> boolean,
	read __le: (Duration, Duration) -> boolean,
	read __tostring: (Duration) -> string,
}>
export type Instant = setmetatable<{}, {
	read __index: { read elapsed: (self: Instant) -> number },
	read __sub: (Instant, Instant) -> Duration,
	read __eq: (Instant, Instant) -> boolean,
	read __lt: (Instant, Instant) -> boolean,
	read __le: (Instant, Instant) -> boolean,
}>

-- `typeof` gives the `__type`, and `getmetatable` the `__metatable`.
local duration_metatable: { [string]: any } = { __type = "duration", __metatable = "The metatable is locked" }
local instant_metatable: { [string]: any } = { __type = "instant", __metatable = "The metatable is locked" }

-- These check an argument of a function that a script calls: the error is at its line, and says what Lute says. They take that argument
-- and all behind it, because Lute tells `nil` from none.

local function refuse(expected: string, place: number, caller: string, ...: unknown): never
	if select("#", ...) == 0 then
		error(`missing argument #{place} to '{caller}' ({expected} expected)`, 4)
	end
	error(`invalid argument #{place} to '{caller}' ({expected} expected, got {typeof((...))})`, 4)
end

-- These two return its seconds, and the nanoseconds on top of them.

local function check_duration(place: number, caller: string, ...: unknown): (number, number)
	local seconds, nanoseconds = spans.parts_of_duration((...))
	if not seconds then
		refuse("duration", place, caller, ...)
	end
	return seconds :: number, nanoseconds :: number
end

local function check_instant(place: number, caller: string, ...: unknown): (number, number)
	local seconds, nanoseconds = spans.parts_of_instant((...))
	if not seconds then
		refuse("instant", place, caller, ...)
	end
	return seconds :: number, nanoseconds :: number
end

-- Like Luau's own library, it takes a text for its number.
local function check_number(place: number, caller: string, ...: unknown): number
	local value: any = ...
	local number = if type(value) == "number" or type(value) == "string" then tonumber(value) else nil
	if not number then
		refuse("number", place, caller, ...)
	end
	return number :: number
end

-- For a function that a script calls: errors are at its line. The seconds are no number if there is no such duration.
local function new_duration(seconds: number, nanoseconds: number): Duration
	-- What Lute has room for. From 2^53 seconds on, 285 million years, a sum is rounded.
	if not (seconds < 2 ^ 63) then
		error("duration is too large", 3)
	end
	return spans.new_duration(duration_metatable, seconds, nanoseconds)
end

local function constructor(name: string, from_count: (count: number) -> (number, number)): (count: number) -> Duration
	return function(...: any)
		local count = check_number(1, name, ...)
		if count < 0 then
			error("duration cannot be negative", 2)
		end
		return new_duration(from_count(count))
	end :: any
end

local function constructor_for_unit(name: string, seconds_per_unit: number): (count: number) -> Duration
	return constructor(name, function(count)
		return time.from_seconds(count * seconds_per_unit)
	end)
end

-- Where Lute takes a whole number, it leaves out the fraction before it looks at the sign.
local function without_fraction(number: number): number
	-- The 0 makes a -0 a 0.
	return if number < 0 then math.ceil(number) + 0 else math.floor(number)
end

-- Not frozen, as in Lute.
local duration = {
	create = function(...: any): Duration
		local seconds = without_fraction(check_number(1, "create", ...))
		local nanoseconds = without_fraction(check_number(2, "create", select(2, ...)))
		if seconds < 0 or nanoseconds < 0 then
			error("duration components cannot be negative", 2)
		end
		local more_seconds, rest = time.from_nanoseconds(nanoseconds)
		return new_duration(seconds + more_seconds, rest)
	end :: (seconds: number, subsecnanos: number) -> Duration,
	nanoseconds = function(...: any): Duration
		local nanoseconds = without_fraction(check_number(1, "nanoseconds", ...))
		if nanoseconds < 0 then
			error("duration cannot be negative", 2)
		end
		return new_duration(time.from_nanoseconds(nanoseconds))
	end :: (count: number) -> Duration,
	microseconds = constructor("microseconds", time.from_microseconds),
	milliseconds = constructor("milliseconds", time.from_milliseconds),
	seconds = constructor("seconds", time.from_seconds),
	minutes = constructor_for_unit("minutes", SECONDS_PER_MINUTE),
	hours = constructor_for_unit("hours", SECONDS_PER_HOUR),
	days = constructor_for_unit("days", SECONDS_PER_DAY),
	weeks = constructor_for_unit("weeks", SECONDS_PER_WEEK),
}

local function in_seconds(seconds: number, nanoseconds: number): number
	return seconds + nanoseconds / NANOSECONDS_PER_SECOND
end

local duration_methods = {}

local function add_duration_method(name: string, result_for: (seconds: number, nanoseconds: number) -> number)
	local caller = `Duration__{name}`
	duration_methods[name] = function(...: any): number
		return result_for(check_duration(1, caller, ...))
	end
end

add_duration_method("toNanoseconds", function(seconds, nanoseconds)
	return seconds * NANOSECONDS_PER_SECOND + nanoseconds
end)
add_duration_method("toMicroseconds", function(seconds, nanoseconds)
	return seconds * MICROSECONDS_PER_SECOND + without_fraction(nanoseconds / NANOSECONDS_PER_MICROSECOND)
end)
add_duration_method("toMilliseconds", function(seconds, nanoseconds)
	return seconds * MILLISECONDS_PER_SECOND + without_fraction(nanoseconds / NANOSECONDS_PER_MILLISECOND)
end)
add_duration_method("toSeconds", in_seconds)
add_duration_method("toMinutes", function(seconds, nanoseconds)
	return in_seconds(seconds, nanoseconds) / SECONDS_PER_MINUTE
end)
add_duration_method("toHours", function(seconds, nanoseconds)
	return in_seconds(seconds, nanoseconds) / SECONDS_PER_HOUR
end)
-- Lute has only whole days and weeks.
add_duration_method("toDays", function(seconds, nanoseconds)
	return without_fraction(in_seconds(seconds, nanoseconds) / SECONDS_PER_DAY)
end)
add_duration_method("toWeeks", function(seconds, nanoseconds)
	return without_fraction(in_seconds(seconds, nanoseconds) / SECONDS_PER_WEEK)
end)
add_duration_method("subsecnanos", function(_, nanoseconds)
	return nanoseconds
end)
add_duration_method("subsecmicros", function(_, nanoseconds)
	return without_fraction(nanoseconds / NANOSECONDS_PER_MICROSECOND)
end)
add_duration_method("subsecmillis", function(_, nanoseconds)
	return without_fraction(nanoseconds / NANOSECONDS_PER_MILLISECOND)
end)
duration_metatable.__index = duration_methods

-- Luau only compares two values with one function for both. That these use `check` gives each kind its own ones, so a duration
-- is no instant.
local function add_comparisons(metatable: { [string]: any }, check: typeof(check_duration), name: string)
	function metatable.__eq(left: unknown, right: unknown): boolean
		local seconds, nanoseconds = check(1, name .. "__eq", left)
		local other_seconds, other_nanoseconds = check(2, name .. "__eq", right)
		return seconds == other_seconds and nanoseconds == other_nanoseconds
	end
	function metatable.__lt(left: unknown, right: unknown): boolean
		local seconds, nanoseconds = check(1, name .. "__lt", left)
		local other_seconds, other_nanoseconds = check(2, name .. "__lt", right)
		return seconds < other_seconds or (seconds == other_seconds and nanoseconds < other_nanoseconds)
	end
	function metatable.__le(left: unknown, right: unknown): boolean
		local seconds, nanoseconds = check(1, name .. "__le", left)
		local other_seconds, other_nanoseconds = check(2, name .. "__le", right)
		return seconds < other_seconds or (seconds == other_seconds and nanoseconds <= other_nanoseconds)
	end
end
add_comparisons(duration_metatable, check_duration, "Duration")
add_comparisons(instant_metatable, check_instant, "Instant")

function duration_metatable.__add(left: unknown, right: unknown): Duration
	local seconds, nanoseconds = check_duration(1, "Duration__add", left)
	local more_seconds, more_nanoseconds = check_duration(2, "Duration__add", right)
	seconds += more_seconds
	nanoseconds += more_nanoseconds
	if nanoseconds >= NANOSECONDS_PER_SECOND then
		return new_duration(seconds + 1, nanoseconds - NANOSECONDS_PER_SECOND)
	end
	return new_duration(seconds, nanoseconds)
end

-- Whole seconds that can be below 0, and nanoseconds that are then still on top of them.
local function difference(seconds: number, nanoseconds: number, less_seconds: number, less_nanoseconds: number): (number, number)
	seconds -= less_seconds
	nanoseconds -= less_nanoseconds
	if nanoseconds < 0 then
		return seconds - 1, nanoseconds + NANOSECONDS_PER_SECOND
	end
	return seconds, nanoseconds
end

-- As in Lute, a result below 0 only loses its seconds: 1 s - 2.5 s is 0.5 s.
function duration_metatable.__sub(left: unknown, right: unknown): Duration
	local seconds, nanoseconds = check_duration(1, "Duration__sub", left)
	seconds, nanoseconds = difference(seconds, nanoseconds, check_duration(2, "Duration__sub", right))
	return new_duration(math.max(seconds, 0), math.max(nanoseconds, 0))
end

function duration_metatable.__mul(left: unknown, factor: unknown): Duration
	local seconds, nanoseconds = check_duration(1, "Duration__mul", left)
	return new_duration(time.multiply(seconds, nanoseconds, check_number(2, "Duration__mul", factor)))
end

function duration_metatable.__div(left: unknown, divisor: unknown): Duration
	local seconds, nanoseconds = check_duration(1, "Duration__div", left)
	return new_duration(time.divide(seconds, nanoseconds, check_number(2, "Duration__div", divisor)))
end

function duration_metatable.__tostring(...: unknown): string
	return string.format("%d.%09d", check_duration(1, "Duration__tostring", ...))
end

local function seconds_since(seconds: number, nanoseconds: number): number
	local seconds_now, nanoseconds_now = time.now()
	return in_seconds(difference(seconds_now, nanoseconds_now, seconds, nanoseconds))
end

local instant_methods = {
	elapsed = function(...: any): number
		return seconds_since(check_instant(1, "Instant__elapsed", ...))
	end,
}
instant_metatable.__index = instant_methods

-- If `left` is the earlier one, the seconds and the nanoseconds of the result are both below 0. Only this makes such a duration.
function instant_metatable.__sub(left: unknown, right: unknown): Duration
	local seconds, nanoseconds = check_instant(1, "Instant__sub", left)
	seconds, nanoseconds = difference(seconds, nanoseconds, check_instant(2, "Instant__sub", right))
	if seconds < 0 and nanoseconds > 0 then
		return new_duration(seconds + 1, nanoseconds - NANOSECONDS_PER_SECOND)
	end
	return new_duration(seconds, nanoseconds)
end

for _, shared in { duration_methods, duration_metatable, instant_methods, instant_metatable } :: { any } do
	table.freeze(shared)
end

return table.freeze({
	now = function(): Instant
		return spans.new_instant(instant_metatable, time.now())
	end,
	since = function(...: any): number
		return seconds_since(check_instant(1, "since", ...))
	end :: (instant: Instant) -> number,
	duration = duration,
})
