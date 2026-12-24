-- create 500,000 objects, of which 10,000 at a time are in use
local Point = {}
Point.__index = Point

function Point.new(x, y)
	return setmetatable({ x = x, y = y }, Point)
end

local used = {}
for round = 1, 50 do
	for i = 1, 10000 do
		used[i] = Point.new(round, round)
	end
end
print(used[10000].y)
