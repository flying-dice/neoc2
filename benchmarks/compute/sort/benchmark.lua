-- sort 100,000 numbers with a comparison of its own
local items, seed = {}, 1
for i = 1, 100000 do
	seed = (seed * 16807) % 2147483647
	items[i] = seed
end

local function work()
	local sorted = table.move(items, 1, #items, 1, {})
	table.sort(sorted, function(a, b)
		return a > b
	end)
	local sum = 0
	for i, item in ipairs(sorted) do
		sum = sum + item * ((i - 1) % 10)
	end
	return string.format("%.0f %.0f %.0f", sorted[1], sorted[#sorted], sum)
end

print(work())
