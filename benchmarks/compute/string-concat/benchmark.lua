-- concatenate two strings, 500,000 times
local words = {}
for i = 1, 1000 do
	words[i] = "w" .. i
end

local joined = {}
for left = 1, 500 do
	for right = 1, 1000 do
		joined[right] = words[left] .. words[right]
	end
end
print(joined[1000])
