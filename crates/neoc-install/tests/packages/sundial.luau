--!strict
-- One entry point over `clock` and `timer`, with a `Duration` of its own. Each function loads what it uses, so loading this
-- file asks for no permission.

-- Not protected with `__metatable`: `table.freeze` takes no table with that.
local DURATION = table.freeze({
    __tostring = function()
        return "sundial.Duration"
    end,
})

export type Duration = typeof(setmetatable({}, DURATION))

-- Only this file has it, so a script can neither read the seconds of a `Duration` nor make one.
local seconds_of = setmetatable({} :: { [Duration]: number }, { __mode = "k" })

local function seconds(n: number): Duration
    local duration = table.freeze(setmetatable({}, DURATION))
    seconds_of[duration] = n
    return duration
end

local function value_of(duration: Duration): number
    local value = seconds_of[duration]
    if value == nil then
        error("this is not a Duration of sundial", 3)
    end
    return value
end

-- `nil` if `other` is the longer one.
local function difference(one: Duration, other: Duration): Duration?
    local longer, shorter = value_of(one), value_of(other)
    local clock = require("clock")
    local result = clock.Duration.from_secs_f64(longer):checked_sub(clock.Duration.from_secs_f64(shorter))
    if result == nil then
        return nil
    end
    return seconds(result:as_secs_f64())
end

local function wait_ms(duration: Duration): number
    local value = value_of(duration)
    local timer = require("timer")
    return timer.wait_ms(timer.Duration.from_secs_f64(value))
end

return table.freeze({ seconds = seconds, difference = difference, wait_ms = wait_ms })
