-- build 200,000 strings, join them and split them again
local function work()
	local pieces = {}
	for i = 1, 200000 do
		pieces[i] = "item" .. i
	end
	local text = table.concat(pieces, ",")
	local back, total = {}, 0
	for piece in string.gmatch(text, "[^,]+") do -- standard Lua has no split
		back[#back + 1] = piece
	end
	for _, piece in ipairs(back) do
		total = total + #piece
	end
	return string.format("%d %d %d", #text, #back, total)
end

print(work())
