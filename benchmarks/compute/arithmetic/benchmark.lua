-- 5 million rounds of +, -, * and /
local function work()
	local x, sum = 0.5, 0.0
	for _ = 1, 5000000 do
		x = 3.75 * x * (1.0 - x)
		sum = sum + x / (1.0 + x)
	end
	return string.format("%.9f %.9f", sum, x)
end

print(work())
