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

local duration = table.freeze({
	create = function(seconds: number, subsecnanos: number): Duration
		check_argument(seconds >= 0 and subsecnanos >= 0, "duration components cannot be negative")
		return from_parts(seconds // 1, subsecnanos // 1)
	end,
	nanoseconds = constructor_for_part_of_second(NANOSECONDS_PER_SECOND),
	microseconds = constructor_for_part_of_second(MICROSECONDS_PER_SECOND),
	milliseconds = constructor_for_part_of_second(MILLISECONDS_PER_SECOND),
	seconds = constructor_for_unit(1),
	minutes = constructor_for_unit(SECONDS_PER_MINUTE),
	hours = constructor_for_unit(SECONDS_PER_HOUR),
	days = constructor_for_unit(SECONDS_PER_DAY),
	weeks = constructor_for_unit(SECONDS_PER_WEEK),
})

local function in_seconds(span: Span): number
	return span.seconds + span.nanoseconds / NANOSECONDS_PER_SECOND
end

function duration_methods.toNanoseconds(self: Duration): number
	return time.count(self.seconds, self.nanoseconds, NANOSECONDS_PER_SECOND)
end

function duration_methods.toMicroseconds(self: Duration): number
	return time.count(self.seconds, self.nanoseconds, MICROSECONDS_PER_SECOND)
end

function duration_methods.toMilliseconds(self: Duration): number
	return time.count(self.seconds, self.nanoseconds, MILLISECONDS_PER_SECOND)
end

function duration_methods.toSeconds(self: Duration): number
	return in_seconds(self)
end

function duration_methods.toMinutes(self: Duration): number
	return in_seconds(self) / SECONDS_PER_MINUTE
end

function duration_methods.toHours(self: Duration): number
	return in_seconds(self) / SECONDS_PER_HOUR
end

-- Lute has only whole days and weeks.
function duration_methods.toDays(self: Duration): number
	return self.seconds // SECONDS_PER_DAY
end

function duration_methods.toWeeks(self: Duration): number
	return self.seconds // SECONDS_PER_WEEK
end

function duration_methods.subsecnanos(self: Duration): number
	return self.nanoseconds
end

function duration_methods.subsecmicros(self: Duration): number
	return self.nanoseconds // (NANOSECONDS_PER_SECOND / MICROSECONDS_PER_SECOND)
end

function duration_methods.subsecmillis(self: Duration): number
	return self.nanoseconds // (NANOSECONDS_PER_SECOND / MILLISECONDS_PER_SECOND)
end

local function difference(left: Span, right: Span): Duration
	return from_parts(left.seconds - right.seconds, left.nanoseconds - right.nanoseconds)
end

local function are_equal(left: Span, right: Span): boolean
	return left.seconds == right.seconds and left.nanoseconds == right.nanoseconds
end

local function is_less(left: Span, right: Span): boolean
	return left.seconds < right.seconds or (left.seconds == right.seconds and left.nanoseconds < right.nanoseconds)
end

local function is_less_or_equal(left: Span, right: Span): boolean
	return not is_less(right, left)
end

local instant_methods = {}
local instant_metatable = {
	__index = instant_methods,
	__sub = difference,
	__eq = are_equal,
	__lt = is_less,
	__le = is_less_or_equal,
}
export type Instant = setmetatable<Span, typeof(instant_metatable)>

local function now(): Instant
	local seconds, nanoseconds = split(time.now(), NANOSECONDS_PER_SECOND)
	return table.freeze(setmetatable({ seconds = seconds, nanoseconds = nanoseconds }, instant_metatable)) :: any
end

local function since(instant: Instant): number
	return in_seconds(difference(now(), instant))
end

function instant_methods.elapsed(self: Instant): number
	return since(self)
end

-- In the metatable only now, because they need functions that make a duration with it.
function duration_metatable.__add(left: Span, right: Span): Duration
	return from_parts(left.seconds + right.seconds, left.nanoseconds + right.nanoseconds)
end
function duration_metatable.__mul(left: Span, factor: number): Duration
	return from_parts(time.multiply(left.seconds, left.nanoseconds, factor))
end
function duration_metatable.__div(left: Span, divisor: number): Duration
	return from_parts(time.divide(left.seconds, left.nanoseconds, divisor))
end
function duration_metatable.__tostring(self: Span): string
	return string.format("%d.%09d", self.seconds, self.nanoseconds)
end
duration_metatable.__sub = difference
duration_metatable.__eq = are_equal
duration_metatable.__lt = is_less
duration_metatable.__le = is_less_or_equal

-- `wait` and `delay` of `@lute/task` call it to get the seconds of a duration.
duration_metatable.__seconds = duration_methods.toSeconds

for _, shared in { duration_methods, duration_metatable, instant_methods, instant_metatable } :: { any } do
	table.freeze(shared)
end

return table.freeze({
	now = now,
	since = since,
	duration = duration,
})
