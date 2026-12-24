-- create 300,000 objects and call a method of each
local Point = {}
Point.__index = Point

function Point.new(x, y)
	return setmetatable({ x = x, y = y }, Point)
end

function Point:norm()
	return self.x * self.x + self.y * self.y
end

local function work()
	local keep, total = {}, 0
	for i = 0, 299999 do
		local point = Point.new(i % 100, i % 7)
		keep[i % 10000 + 1] = point
		total = total + point:norm()
	end
	return string.format("%.0f %.0f", total, keep[10000]:norm())
end

print(work())
