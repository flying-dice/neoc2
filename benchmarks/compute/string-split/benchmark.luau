-- split a text into 1,000 strings, 1,000 times
local words = {}
for i = 1, 1000 do
	words[i] = "w" .. i
end
local text = table.concat(words, ",")

local parts
for _ = 1, 1000 do
	parts = string.split(text, ",")
end
print(#parts)
