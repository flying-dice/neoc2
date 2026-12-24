-- sort a copy of 10,000 numbers with a comparison function, 10 times
local numbers, seed = {}, 1
for i = 1, 10000 do
	seed = (seed * 16807) % 2147483647
	numbers[i] = seed
end

local sorted
for _ = 1, 10 do
	sorted = table.move(numbers, 1, #numbers, 1, {})
	table.sort(sorted, function(a, b)
		return a > b
	end)
end
print(sorted[5000])
