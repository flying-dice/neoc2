-- 5 million rounds of +, -, * and /
local x, sum = 0.5, 0
for _ = 1, 5000000 do
	x = 3.75 * x * (1 - x)
	sum = sum + x / (1 + x)
end
print(math.floor(sum))
