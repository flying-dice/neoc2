--!strict
-- `@lute/time`, with the results of Lute 1.0.0. It differs in these points:
--
-- - A duration or an instant is a frozen table with whole seconds, and the nanoseconds on top of them. So `typeof` gives `table`.
-- - What Lute has no result for, or one that is no duration, is an error. That is so for a division by 0, and for more than 292 years
--   in nanoseconds. But numbers above 2^31 are taken as they are where Lute only has room for an `int`.
-- - The time between two instants is exact. Lute rounds it to 7 digits.
local time = require("@rust/lute").time

local NANOSECONDS_PER_SECOND = 1_000_000_000
local NANOSECONDS_PER_MICROSECOND = 1_000
local NANOSECONDS_PER_MILLISECOND = 1_000_000
local MICROSECONDS_PER_SECOND = 1_000_000
local MILLISECONDS_PER_SECOND = 1_000
local SECONDS_PER_MINUTE = 60
local SECONDS_PER_HOUR = 60 * SECONDS_PER_MINUTE
local SECONDS_PER_DAY = 24 * SECONDS_PER_HOUR
local SECONDS_PER_WEEK = 7 * SECONDS_PER_DAY

type Span = { read seconds: number, read nanoseconds: number }
export type Duration = setmetatable<Span, {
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
export type Instant = setmetatable<Span, {
	read __index: { read elapsed: (self: Instant) -> number },
	read __sub: (Instant, Instant) -> Duration,
	read __eq: (Instant, Instant) -> boolean,
	read __lt: (Instant, Instant) -> boolean,
	read __le: (Instant, Instant) -> boolean,
}>

-- Both kinds are tables with the same fields, and only their metatables tell them apart.
local duration_metatable: { [string]: any } = {}
local instant_metatable: { [string]: any } = {}

local function type_of(value: unknown): string
	local metatable = if type(value) == "table" then getmetatable(value :: any) else nil
	if metatable == duration_metatable then
		return "duration"
	end
	return if metatable == instant_metatable then "instant" else typeof(value)
end

-- These check an argument of a function that a script calls: the error is at its line, and says what Lute says. They take that argument
-- and all behind it, because Lute tells `nil` from none.

local function refuse(expected: string, place: number, caller: string, ...: unknown): never
	if select("#", ...) == 0 then
		error(`missing argument #{place} to '{caller}' ({expected} expected)`, 4)
	end
	error(`invalid argument #{place} to '{caller}' ({expected} expected, got {type_of((...))})`, 4)
end

local function check_span(expected: "duration" | "instant", place: number, caller: string, ...: unknown): Span
	local value: any = ...
	if type_of(value) ~= expected then
		refuse(expected, place, caller, ...)
	end
	return value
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
	return table.freeze(setmetatable({ seconds = seconds, nanoseconds = nanoseconds }, duration_metatable)) :: any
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
	return if number < 0 then math.ceil(number) else math.floor(number)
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

local function in_seconds(span: Span): number
	return span.seconds + span.nanoseconds / NANOSECONDS_PER_SECOND
end

local duration_methods = {}

local function add_duration_method(name: string, result_for: (span: Span) -> number)
	local caller = `Duration__{name}`
	duration_methods[name] = function(...: any): number
		return result_for((check_span("duration", 1, caller, ...)))
	end
end

add_duration_method("toNanoseconds", function(span)
	return span.seconds * NANOSECONDS_PER_SECOND + span.nanoseconds
end)
add_duration_method("toMicroseconds", function(span)
	return span.seconds * MICROSECONDS_PER_SECOND + span.nanoseconds // NANOSECONDS_PER_MICROSECOND
end)
add_duration_method("toMilliseconds", function(span)
	return span.seconds * MILLISECONDS_PER_SECOND + span.nanoseconds // NANOSECONDS_PER_MILLISECOND
end)
add_duration_method("toSeconds", in_seconds)
add_duration_method("toMinutes", function(span)
	return in_seconds(span) / SECONDS_PER_MINUTE
end)
add_duration_method("toHours", function(span)
	return in_seconds(span) / SECONDS_PER_HOUR
end)
-- Lute has only whole days and weeks.
add_duration_method("toDays", function(span)
	return in_seconds(span) // SECONDS_PER_DAY
end)
add_duration_method("toWeeks", function(span)
	return in_seconds(span) // SECONDS_PER_WEEK
end)
add_duration_method("subsecnanos", function(span)
	return span.nanoseconds
end)
add_duration_method("subsecmicros", function(span)
	return span.nanoseconds // NANOSECONDS_PER_MICROSECOND
end)
add_duration_method("subsecmillis", function(span)
	return span.nanoseconds // NANOSECONDS_PER_MILLISECOND
end)
duration_metatable.__index = duration_methods

local function is_less(left: Span, right: Span): boolean
	return left.seconds < right.seconds or (left.seconds == right.seconds and left.nanoseconds < right.nanoseconds)
end

-- Luau only compares two values with one function for both. That these use `kind` gives each kind its own ones, so a duration
-- is no instant.
local function add_comparisons(metatable: { [string]: any }, kind: "duration" | "instant", name: string)
	function metatable.__eq(left: Span, right: Span): boolean
		check_span(kind, 1, name .. "__eq", left)
		check_span(kind, 2, name .. "__eq", right)
		return left.seconds == right.seconds and left.nanoseconds == right.nanoseconds
	end
	function metatable.__lt(left: Span, right: Span): boolean
		check_span(kind, 1, name .. "__lt", left)
		check_span(kind, 2, name .. "__lt", right)
		return is_less(left, right)
	end
	function metatable.__le(left: Span, right: Span): boolean
		check_span(kind, 1, name .. "__le", left)
		check_span(kind, 2, name .. "__le", right)
		return not is_less(right, left)
	end
end
add_comparisons(duration_metatable, "duration", "Duration")
add_comparisons(instant_metatable, "instant", "Instant")

function duration_metatable.__add(left: Span, right: Span): Duration
	check_span("duration", 1, "Duration__add", left)
	check_span("duration", 2, "Duration__add", right)
	local more_seconds, nanoseconds = time.from_nanoseconds(left.nanoseconds + right.nanoseconds)
	return new_duration(left.seconds + right.seconds + more_seconds, nanoseconds)
end

-- How much later `left` is, as whole seconds that can be below 0, and nanoseconds that cannot.
local function difference(left: Span, right: Span): (number, number)
	local seconds, nanoseconds = left.seconds - right.seconds, left.nanoseconds - right.nanoseconds
	if nanoseconds < 0 then
		return seconds - 1, nanoseconds + NANOSECONDS_PER_SECOND
	end
	return seconds, nanoseconds
end

-- As in Lute, a result below 0 only loses its seconds: 1 s - 2.5 s is 0.5 s.
function duration_metatable.__sub(left: Span, right: Span): Duration
	check_span("duration", 1, "Duration__sub", left)
	check_span("duration", 2, "Duration__sub", right)
	local seconds, nanoseconds = difference(left, right)
	return new_duration(math.max(seconds, 0), nanoseconds)
end

function duration_metatable.__mul(left: Span, factor: number): Duration
	check_span("duration", 1, "Duration__mul", left)
	factor = check_number(2, "Duration__mul", factor)
	return new_duration(time.multiply(left.seconds, left.nanoseconds, factor))
end

function duration_metatable.__div(left: Span, divisor: number): Duration
	check_span("duration", 1, "Duration__div", left)
	divisor = check_number(2, "Duration__div", divisor)
	return new_duration(time.divide(left.seconds, left.nanoseconds, divisor))
end

function duration_metatable.__tostring(self: Span): string
	return string.format("%d.%09d", self.seconds, self.nanoseconds)
end

-- `wait` and `delay` of `@lute/task` call it to get the seconds of a duration.
duration_metatable.__seconds = in_seconds

local function now(): Instant
	local seconds, nanoseconds = time.from_nanoseconds(time.now())
	return table.freeze(setmetatable({ seconds = seconds, nanoseconds = nanoseconds }, instant_metatable)) :: any
end

local function seconds_since(instant: Span): number
	local seconds, nanoseconds = difference(now(), instant)
	return seconds + nanoseconds / NANOSECONDS_PER_SECOND
end

local instant_methods = {
	elapsed = function(...: any): number
		return seconds_since((check_span("instant", 1, "Instant__elapsed", ...)))
	end,
}
instant_metatable.__index = instant_methods

-- Nothing if `left` is the earlier one.
function instant_metatable.__sub(left: Span, right: Span): Duration
	check_span("instant", 1, "Instant__sub", left)
	check_span("instant", 2, "Instant__sub", right)
	local seconds, nanoseconds = difference(left, right)
	if seconds < 0 then
		return new_duration(0, 0)
	end
	return new_duration(seconds, nanoseconds)
end

for _, shared in { duration_methods, duration_metatable, instant_methods, instant_metatable } :: { any } do
	table.freeze(shared)
end

return table.freeze({
	now = now,
	since = function(...: any): number
		return seconds_since((check_span("instant", 1, "since", ...)))
	end :: (instant: Instant) -> number,
	duration = duration,
})
