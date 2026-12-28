local duration = require("@lute/time").duration
print(tostring(duration.seconds(1.2)), tostring(duration.milliseconds(1200)))
print(tostring(duration.seconds("1.5")), tostring(duration.minutes("0x10")))
print(duration.milliseconds(1000.3):subsecnanos(), duration.milliseconds(1e10 + 0.3):subsecnanos())
print(tostring(duration.create(10000000, 1) * 1), tostring(duration.seconds(2 ^ 40)))
print(tostring(duration.seconds(1) * 0.7), tostring(duration.seconds(3) / 2.5))
print(tostring(duration.seconds(1) - duration.seconds(2.5)), tostring(duration.seconds(1) * -1))
print(duration.create(8639999, 999999999):toDays())
print(pcall(function() return tostring(duration.hours(1)/-0) end))
