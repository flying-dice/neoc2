--!strict
-- `@lute/time`. A duration or an instant is a frozen table with whole seconds, and the nanoseconds on top of them.
--
-- The constructors give the same numbers as in Lute 1.0.0: `seconds(1.2)` is 1.199999999 in both. What Lute makes a wrong
-- duration of, such as a division by 0, is an error here.
local time = require("@rust/lute").time

local NANOSECONDS_PER_SECOND = 1_000_000_000
local MICROSECONDS_PER_SECOND = 1_000_000
local MILLISECONDS_PER_SECOND = 1_000
local SECONDS_PER_MINUTE = 60
local SECONDS_PER_HOUR = 60 * SECONDS_PER_MINUTE
local SECONDS_PER_DAY = 24 * SECONDS_PER_HOUR
local SECONDS_PER_WEEK = 7 * SECONDS_PER_DAY
-- From here on, a number does not hold every whole number any more.
local EXACT_INTEGER_LIMIT = 2 ^ 53

type Span = { read seconds: number, read nanoseconds: number }

local duration_methods = {}
local duration_metatable = { __index = duration_methods }
local instant_methods = {}
local instant_metatable = { __index = instant_methods }
export type Duration = setmetatable<Span, {
	read __index: typeof(duration_methods),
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
	read __index: typeof(instant_methods),
	read __sub: (Instant, Instant) -> Duration,
	read __eq: (Instant, Instant) -> boolean,
	read __lt: (Instant, Instant) -> boolean,
	read __le: (Instant, Instant) -> boolean,
}>

-- How often `unit` is in `count` as a whole, and what is left. From 2^53 on, `//` and `%` can be off by one.
local function split(count: number, unit: number): (number, number)
	local rest = math.fmod(count, unit)
	if rest < 0 then
		rest += unit
	end
	if count < EXACT_INTEGER_LIMIT then
		return count // unit, rest
	end
	local quotient = time.divide(count, 0, unit)
	return quotient, rest
end

-- For a function that a script calls: errors are at its line. The nanoseconds are whole, and can be a second or more, or
-- less than 0. A result below 0 becomes 0, as in Lute. From 2^53 seconds on, 285 million years, a number does not hold
-- every second any more, so that is an error, and so is a division by 0.
local function from_parts(seconds: number, nanoseconds: number): Duration
	local more_seconds, rest = split(nanoseconds, NANOSECONDS_PER_SECOND)
	seconds, nanoseconds = seconds + more_seconds, rest
	if not (seconds > -math.huge and seconds < EXACT_INTEGER_LIMIT) then
		error("duration is too large", 3)
	end
	if seconds < 0 then
		seconds, nanoseconds = 0, 0
	end
	return table.freeze(setmetatable({ seconds = seconds, nanoseconds = nanoseconds }, duration_metatable)) :: any
end

-- For a constructor that a script calls: the error is at its line.
local function check_argument(is_right: boolean, message: string)
	if not is_right then
		error(message, 3)
	end
end

-- Makes durations from a number of this unit, which is at least a second long.
local function constructor_for_unit(seconds_per_unit: number): (count: number) -> Duration
	return function(count)
		check_argument(count >= 0, "duration cannot be negative")
		local seconds = count * seconds_per_unit
		return from_parts(seconds // 1, seconds % 1 * NANOSECONDS_PER_SECOND // 1)
	end
end

local function constructor_for_part_of_second(parts_per_second: number): (count: number) -> Duration
	local nanoseconds_per_part = NANOSECONDS_PER_SECOND / parts_per_second
	return function(count)
		check_argument(count >= 0, "duration cannot be negative")
		local seconds, rest = split(count, parts_per_second)
		return from_parts(seconds, rest * nanoseconds_per_part // 1)
	end
end

-- Unlike with the others, Lute makes nanoseconds of the whole count first, and that rounds in another way.
local function milliseconds(count: number): Duration
	check_argument(count >= 0, "duration cannot be negative")
	local nanoseconds = count * (NANOSECONDS_PER_SECOND / MILLISECONDS_PER_SECOND)
	if nanoseconds < EXACT_INTEGER_LIMIT then
		return from_parts(0, nanoseconds // 1)
	end
	local seconds, rest = split(count, MILLISECONDS_PER_SECOND)
	return from_parts(seconds, rest * (NANOSECONDS_PER_SECOND / MILLISECONDS_PER_SECOND) // 1)
end

local duration = table.freeze({
	create = function(seconds: number, subsecnanos: number): Duration
		check_argument(seconds >= 0 and subsecnanos >= 0, "duration components cannot be negative")
		return from_parts(seconds // 1, subsecnanos // 1)
	end,
	nanoseconds = constructor_for_part_of_second(NANOSECONDS_PER_SECOND),
	microseconds = constructor_for_part_of_second(MICROSECONDS_PER_SECOND),
	milliseconds = milliseconds,
	seconds = constructor_for_unit(1),
	minutes = constructor_for_unit(SECONDS_PER_MINUTE),
	hours = constructor_for_unit(SECONDS_PER_HOUR),
	days = constructor_for_unit(SECONDS_PER_DAY),
	weeks = constructor_for_unit(SECONDS_PER_WEEK),
})

-- Both kinds are tables with the same fields, and only their metatables tell them apart.
local function type_of(value: unknown): string
	local metatable = if type(value) == "table" then getmetatable(value :: any) else nil
	if metatable == duration_metatable then
		return "duration"
	end
	return if metatable == instant_metatable then "instant" else typeof(value)
end

-- For a function that a script calls: the error is at its line, and says what Lute says.
local function check_type(expected: string, value: unknown, place: number, caller: string)
	local found = type_of(value)
	if found ~= expected then
		error(`invalid argument #{place} to '{caller}' ({expected} expected, got {found})`, 3)
	end
end

local function in_seconds(span: Span): number
	return span.seconds + span.nanoseconds / NANOSECONDS_PER_SECOND
end

function duration_methods.toNanoseconds(self: Duration): number
	check_type("duration", self, 1, "Duration__toNanoseconds")
	return time.count(self.seconds, self.nanoseconds, NANOSECONDS_PER_SECOND)
end

function duration_methods.toMicroseconds(self: Duration): number
	check_type("duration", self, 1, "Duration__toMicroseconds")
	return time.count(self.seconds, self.nanoseconds, MICROSECONDS_PER_SECOND)
end

function duration_methods.toMilliseconds(self: Duration): number
	check_type("duration", self, 1, "Duration__toMilliseconds")
	return time.count(self.seconds, self.nanoseconds, MILLISECONDS_PER_SECOND)
end

function duration_methods.toSeconds(self: Duration): number
	check_type("duration", self, 1, "Duration__toSeconds")
	return in_seconds(self)
end

function duration_methods.toMinutes(self: Duration): number
	check_type("duration", self, 1, "Duration__toMinutes")
	return in_seconds(self) / SECONDS_PER_MINUTE
end

function duration_methods.toHours(self: Duration): number
	check_type("duration", self, 1, "Duration__toHours")
	return in_seconds(self) / SECONDS_PER_HOUR
end

-- Lute has only whole days and weeks.
function duration_methods.toDays(self: Duration): number
	check_type("duration", self, 1, "Duration__toDays")
	return self.seconds // SECONDS_PER_DAY
end

function duration_methods.toWeeks(self: Duration): number
	check_type("duration", self, 1, "Duration__toWeeks")
	return self.seconds // SECONDS_PER_WEEK
end

function duration_methods.subsecnanos(self: Duration): number
	check_type("duration", self, 1, "Duration__subsecnanos")
	return self.nanoseconds
end

function duration_methods.subsecmicros(self: Duration): number
	check_type("duration", self, 1, "Duration__subsecmicros")
	return self.nanoseconds // (NANOSECONDS_PER_SECOND / MICROSECONDS_PER_SECOND)
end

function duration_methods.subsecmillis(self: Duration): number
	check_type("duration", self, 1, "Duration__subsecmillis")
	return self.nanoseconds // (NANOSECONDS_PER_SECOND / MILLISECONDS_PER_SECOND)
end

local function is_less(left: Span, right: Span): boolean
	return left.seconds < right.seconds or (left.seconds == right.seconds and left.nanoseconds < right.nanoseconds)
end

-- Luau only compares two values with one function for both. That these use `kind` gives each kind its own ones, so a duration
-- is no instant.
local function add_comparisons(metatable: { [string]: unknown }, kind: string, name: string)
	local function check_types(left: Span, right: Span, caller: string)
		check_type(kind, left, 1, name .. caller)
		check_type(kind, right, 2, name .. caller)
	end
	function metatable.__eq(left: Span, right: Span): boolean
		check_types(left, right, "__eq")
		return left.seconds == right.seconds and left.nanoseconds == right.nanoseconds
	end
	function metatable.__lt(left: Span, right: Span): boolean
		check_types(left, right, "__lt")
		return is_less(left, right)
	end
	function metatable.__le(left: Span, right: Span): boolean
		check_types(left, right, "__le")
		return not is_less(right, left)
	end
end

local function now(): Instant
	local seconds, nanoseconds = split(time.now(), NANOSECONDS_PER_SECOND)
	return table.freeze(setmetatable({ seconds = seconds, nanoseconds = nanoseconds }, instant_metatable)) :: any
end

local function seconds_since(instant: Span): number
	local present = now()
	return present.seconds - instant.seconds + (present.nanoseconds - instant.nanoseconds) / NANOSECONDS_PER_SECOND
end

function instant_methods.elapsed(self: Instant): number
	check_type("instant", self, 1, "Instant__elapsed")
	return seconds_since(self)
end

-- In the metatables only now, because they need functions that make a duration with one of them.
function duration_metatable.__add(left: Span, right: Span): Duration
	check_type("duration", left, 1, "Duration__add")
	check_type("duration", right, 2, "Duration__add")
	return from_parts(left.seconds + right.seconds, left.nanoseconds + right.nanoseconds)
end
function duration_metatable.__sub(left: Span, right: Span): Duration
	check_type("duration", left, 1, "Duration__sub")
	check_type("duration", right, 2, "Duration__sub")
	return from_parts(left.seconds - right.seconds, left.nanoseconds - right.nanoseconds)
end
function duration_metatable.__mul(left: Span, factor: number): Duration
	check_type("duration", left, 1, "Duration__mul")
	check_type("number", tonumber(factor) or factor, 2, "Duration__mul")
	return from_parts(time.multiply(left.seconds, left.nanoseconds, factor))
end
function duration_metatable.__div(left: Span, divisor: number): Duration
	check_type("duration", left, 1, "Duration__div")
	check_type("number", tonumber(divisor) or divisor, 2, "Duration__div")
	return from_parts(time.divide(left.seconds, left.nanoseconds, divisor))
end
function duration_metatable.__tostring(self: Span): string
	return string.format("%d.%09d", self.seconds, self.nanoseconds)
end
function instant_metatable.__sub(left: Span, right: Span): Duration
	check_type("instant", left, 1, "Instant__sub")
	check_type("instant", right, 2, "Instant__sub")
	return from_parts(left.seconds - right.seconds, left.nanoseconds - right.nanoseconds)
end
add_comparisons(duration_metatable :: any, "duration", "Duration")
add_comparisons(instant_metatable :: any, "instant", "Instant")

-- `wait` and `delay` of `@lute/task` call it to get the seconds of a duration.
duration_metatable.__seconds = duration_methods.toSeconds

for _, shared in { duration_methods, duration_metatable, instant_methods, instant_metatable } :: { any } do
	table.freeze(shared)
end

return table.freeze({
	now = now,
	since = function(instant: Instant): number
		check_type("instant", instant, 1, "since")
		return seconds_since(instant)
	end,
	duration = duration,
})
