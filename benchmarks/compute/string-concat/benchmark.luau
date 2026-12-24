-- build 200,000 strings, join them and split them again
local function work()
	local pieces = table.create(200000)
	for i = 1, 200000 do
		pieces[i] = "item" .. i
	end
	local text = table.concat(pieces, ",")
	local back = string.split(text, ",")
	local total = 0
	for _, piece in back do
		total += #piece
	end
	return string.format("%d %d %d", #text, #back, total)
end

print(work())
