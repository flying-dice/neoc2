-- call a method of one object 3 million times
local Counter = {}
Counter.__index = Counter

function Counter:add(n)
	self.count = self.count + n
end

local counter = setmetatable({ count = 0 }, Counter)
for _ = 1, 3000000 do
	counter:add(1)
end
print(counter.count)
