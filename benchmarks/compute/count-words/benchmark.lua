-- count 1,000 words 3,000 times each, in one table
local words = {}
for i = 1, 1000 do
	words[i] = "w" .. i
end

local counts = {}
for _ = 1, 3000 do
	for _, word in ipairs(words) do
		counts[word] = (counts[word] or 0) + 1
	end
end
print(counts.w7)
