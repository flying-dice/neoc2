local function work()
	local pieces = {}
	for i = 1, 200000 do
		pieces[i] = "item" .. i
	end
	local text = table.concat(pieces, ",")
	local count, total = 0, 0
	-- Standard Lua has no split, so this only walks the pieces; text.luau builds a list of them.
	for piece in string.gmatch(text, "[^,]+") do
		count = count + 1
		total = total + #piece
	end
	return string.format("%d %d %d", #text, count, total)
end
