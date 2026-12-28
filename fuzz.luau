local time = require("@lute/time")
local d = time.duration
local seed = 12345
local function random() seed = (seed * 1103515245 + 12345) % 2147483648 return seed / 2147483648 end
local function number(limit) local e = random() * (math.log(limit) + 23) - 23 local n = math.exp(e) if random() < 0.4 then n = math.floor(n) end return n end
local names = { microseconds = 2^63, milliseconds = 9.2e12, seconds = 2^62, minutes = 1e17, hours = 1e15, days = 1e13, weeks = 1e12, nanoseconds = 2^31 }
local order = {} for k in names do table.insert(order, k) end table.sort(order)
local kept = { d.seconds(0) }
for i = 1, 30000 do
	local name = order[1 + (i % 8)]
	local n = number(names[name])
	if n ~= 1e6 then
	local x = d[name](n)
	print(name, string.format("%.17g", n), x, x:subsecnanos())
	if n * 1 < 9e9 and x:toSeconds() < 9.2e9 then
		local y = kept[1 + math.floor(random() * #kept)]
		kept[1 + #kept % 500 ] = x
		if #kept > 500 then table.remove(kept, 1) end
		print(x + y, x - y, y - x, x < y, x <= y, x == y)
		for _, m in { "toNanoseconds", "toMicroseconds", "toMilliseconds", "toSeconds", "toMinutes", "toHours", "toDays", "toWeeks", "subsecmicros", "subsecmillis" } do print(m, string.format("%.17g", x[m](x))) end
		local f = number(1e6)
		if x:toSeconds() * f < 9.2e9 then print("*", string.format("%.17g", f), x * f) end
		if x:toSeconds() / f < 9.2e9 then print("/", string.format("%.17g", f), x / f) end
	end end
end
