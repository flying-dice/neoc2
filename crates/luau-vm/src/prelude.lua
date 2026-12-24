-- What scripts expect of Luau's library and LuaJIT lacks. Not all of it: no buffer, vector, utf8 or frozen tables.
local type, next, floor, getmetatable = type, next, math.floor, getmetatable
local find, sub, band, bor, bxor = string.find, string.sub, bit.band, bit.bor, bit.bxor

function __iterate(object, state, first)
	if type(object) ~= "table" then
		return object, state, first
	end
	local meta = getmetatable(object)
	if meta and meta.__iter then
		return meta.__iter(object)
	end
	return next, object, nil
end

function __floor_divide(a, b)
	if type(a) == "userdata" or type(b) == "userdata" then
		return getmetatable(type(a) == "userdata" and a or b).__idiv(a, b)
	end
	return floor(a / b)
end

function typeof(...)
	local value = ...
	return __typename(value)
end

function string.split(text, separator)
	separator = separator or ","
	local parts, count, start = {}, 0, 1
	if separator == "" then
		for i = 1, #text do
			parts[i] = sub(text, i, i)
		end
		return parts
	end
	while true do
		local from, to = find(text, separator, start, true)
		count = count + 1
		if not from then
			parts[count] = sub(text, start)
			return parts
		end
		parts[count] = sub(text, start, from - 1)
		start = to + 1
	end
end

function table.clear(t)
	for key in next, t do
		t[key] = nil
	end
end

function table.clone(t)
	local copy = {}
	for key, value in next, t do
		copy[key] = value
	end
	return setmetatable(copy, getmetatable(t))
end

function table.create(count, value)
	local t = {}
	if value ~= nil then
		for i = 1, count do
			t[i] = value
		end
	end
	return t
end

function table.find(t, value, start)
	for i = start or 1, #t do
		if t[i] == value then
			return i
		end
	end
	return nil
end

function math.clamp(number, min, max)
	return number < min and min or number > max and max or number
end

function math.sign(number)
	return number > 0 and 1 or number < 0 and -1 or 0
end

function math.round(number)
	return number < 0 and math.ceil(number - 0.5) or floor(number + 0.5)
end

-- LuaJIT's `bit` gives numbers below 2^31, some of them negative. Luau's `bit32` gives them from 0 to 2^32 - 1.
local bnot, lshift, rshift, arshift = bit.bnot, bit.lshift, bit.rshift, bit.arshift
local rol, ror, bswap = bit.rol, bit.ror, bit.bswap

bit32 = {
	band = function(...) return band(...) % 4294967296 end,
	bor = function(...) return bor(...) % 4294967296 end,
	bxor = function(...) return bxor(...) % 4294967296 end,
	btest = function(...) return band(...) ~= 0 end,
	bnot = function(a) return bnot(a) % 4294967296 end,
	lshift = function(a, n) return n > 31 and 0 or lshift(a, n) % 4294967296 end,
	rshift = function(a, n) return n > 31 and 0 or rshift(a, n) % 4294967296 end,
	arshift = function(a, n) return arshift(a, n > 31 and 31 or n) % 4294967296 end,
	lrotate = function(a, n) return rol(a, n) % 4294967296 end,
	rrotate = function(a, n) return ror(a, n) % 4294967296 end,
	byteswap = function(a) return bswap(a) % 4294967296 end,
	extract = function(a, from, width) return floor(a % 4294967296 / 2 ^ from) % 2 ^ (width or 1) end,
	replace = function(a, value, from, width)
		local mask = 2 ^ (width or 1) - 1
		return bor(band(a, bnot(lshift(mask, from))), lshift(band(value, mask), from)) % 4294967296
	end,
	countlz = function(a)
		a = a % 4294967296
		local count = 32
		while a >= 1 do
			a, count = a / 2, count - 1
		end
		return count
	end,
	countrz = function(a)
		a = a % 4294967296
		if a == 0 then return 32 end
		local count = 0
		while a % 2 == 0 do
			a, count = a / 2, count + 1
		end
		return count
	end,
}
bit = nil
