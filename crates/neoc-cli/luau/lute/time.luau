--!strict
--!optimize 1
-- `@lute/time`. How its results compare to those of Lute 1.0.0 is at the top of `crates/luau-vm/src/time/timespec.rs`.
local time = require("@neoc/time")

-- The types of Lute's `definitions/time.luau`.
type Frozen = typeof(table.freeze({}))
export type Duration = setmetatable<Frozen, {
	read __metatable: "The metatable is locked!",
	read __index: typeof(table.freeze({} :: {
		toNanoseconds: (self: Duration) -> number,
		toMicroseconds: (self: Duration) -> number,
		toMilliseconds: (self: Duration) -> number,
		toSeconds: (self: Duration) -> number,
		toMinutes: (self: Duration) -> number,
		toHours: (self: Duration) -> number,
		toDays: (self: Duration) -> number,
		toWeeks: (self: Duration) -> number,
		subsecnanos: (self: Duration) -> number,
		subsecmicros: (self: Duration) -> number,
		subsecmillis: (self: Duration) -> number,
	})),
	read __add: (Duration, Duration) -> Duration,
	read __sub: (Duration, Duration) -> Duration,
	read __mul: (Duration, number) -> Duration,
	read __div: (Duration, number) -> Duration,
	read __eq: (Duration, Duration) -> boolean,
	read __lt: (Duration, Duration) -> boolean,
	read __le: (Duration, Duration) -> boolean,
}>
export type Instant = setmetatable<Frozen, {
	read __metatable: "The metatable is locked!",
	read __index: typeof(table.freeze({} :: { elapsed: (self: Instant) -> number })),
	read __sub: (Instant, Instant) -> Duration,
	read __eq: (Instant, Instant) -> boolean,
	read __lt: (Instant, Instant) -> boolean,
	read __le: (Instant, Instant) -> boolean,
}>

return table.freeze({
	now = time.now,
	since = time.since,
	-- Not frozen, as in Lute.
	duration = {
		create = time.create,
		nanoseconds = time.nanoseconds,
		microseconds = time.microseconds,
		milliseconds = time.milliseconds,
		seconds = time.seconds,
		minutes = time.minutes,
		hours = time.hours,
		days = time.days,
		weeks = time.weeks,
	},
} :: {
	now: () -> Instant,
	since: (instant: Instant) -> number,
	duration: {
		create: (seconds: number, subsecnanos: number) -> Duration,
		nanoseconds: (count: number) -> Duration,
		microseconds: (count: number) -> Duration,
		milliseconds: (count: number) -> Duration,
		seconds: (count: number) -> Duration,
		minutes: (count: number) -> Duration,
		hours: (count: number) -> Duration,
		days: (count: number) -> Duration,
		weeks: (count: number) -> Duration,
	},
})
