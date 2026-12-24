-- make 500,000 words and count them in a table
local words, seed = {}, 1
for i = 1, 500000 do
	seed = (seed * 171 + 11213) % 53125
	words[i] = "w" .. (seed % 5000)
end

local function work()
	local counts = {}
	for _, word in ipairs(words) do
		counts[word] = (counts[word] or 0) + 1
	end
	local distinct, most = 0, 0
	for _, count in pairs(counts) do
		distinct = distinct + 1
		most = math.max(most, count)
	end
	return string.format("%d %d %d", distinct, most, counts["w7"] or 0)
end

print(work())
