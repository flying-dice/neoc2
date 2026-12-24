-- join a list of 1,000 strings into one, 2,000 times
local words = {}
for i = 1, 1000 do
	words[i] = "w" .. i
end

local text
for _ = 1, 2000 do
	text = table.concat(words, ",")
end
print(#text)
