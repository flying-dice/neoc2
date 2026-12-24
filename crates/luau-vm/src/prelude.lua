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

-- LuaJIT cannot compile a comparison that its own `table.sort` calls from C. In Lua it can, and that is several times as fast.
local c_sort = table.sort

local function insertion_sort(t, first, last, less)
	for i = first + 1, last do
		local value, j = t[i], i - 1
		while j >= first and less(value, t[j]) do
			t[j + 1] = t[j]
			j = j - 1
		end
		t[j + 1] = value
	end
end

-- Quicksort. Gives up, with everything still in `t`, when it splits `t` badly or `less` contradicts itself.
local function quick_sort(t, first, last, less, splits_left)
	while last - first > 12 do
		if splits_left == 0 then
			return false
		end
		splits_left = splits_left - 1
		local middle = floor((first + last) / 2)
		local a, pivot, c = t[first], t[middle], t[last]
		if less(pivot, a) then
			a, pivot = pivot, a
		end
		if less(c, pivot) then
			pivot, c = c, pivot
			if less(pivot, a) then
				a, pivot = pivot, a
			end
		end
		t[first], t[middle], t[last] = a, pivot, c
		local left, right = first, last
		while true do
			repeat
				left = left + 1
			until left >= last or not less(t[left], pivot)
			repeat
				right = right - 1
			until right <= first or not less(pivot, t[right])
			if left >= right then
				break
			end
			t[left], t[right] = t[right], t[left]
		end
		-- The smaller part first, so that this stays shallow.
		if right - first < last - right then
			if not quick_sort(t, first, right, less, splits_left) then
				return false
			end
			first = right + 1
		else
			if not quick_sort(t, right + 1, last, less, splits_left) then
				return false
			end
			last = right
		end
	end
	insertion_sort(t, first, last, less)
	return true
end

function table.sort(t, less)
	if not less or not quick_sort(t, 1, #t, less, 64) then
		c_sort(t, less)
	end
end

-- LuaJIT's `bit` gives numbers below 2^31, some of them negative. Luau's `bit32` gives them from 0 to 2^32 - 1.
-- Going through memory as an unsigned integer is what LuaJIT compiles best: `% 4294967296` leaves its fast integers.
local slot = __ffi.new("union { int32_t as_signed; uint32_t as_unsigned; }")
local function unsigned(a)
	slot.as_signed = a
	return slot.as_unsigned
end


local bnot, lshift, rshift, arshift = bit.bnot, bit.lshift, bit.rshift, bit.arshift
local rol, ror, bswap = bit.rol, bit.ror, bit.bswap

bit32 = {
	band = function(...) return unsigned(band(...)) end,
	bor = function(...) return unsigned(bor(...)) end,
	bxor = function(...) return unsigned(bxor(...)) end,
	btest = function(...) return band(...) ~= 0 end,
	bnot = function(a) return unsigned(bnot(a)) end,
	lshift = function(a, n) return n > 31 and 0 or unsigned(lshift(a, n)) end,
	rshift = function(a, n) return n > 31 and 0 or unsigned(rshift(a, n)) end,
	arshift = function(a, n) return unsigned(arshift(a, n > 31 and 31 or n)) end,
	lrotate = function(a, n) return unsigned(rol(a, n)) end,
	rrotate = function(a, n) return unsigned(ror(a, n)) end,
	byteswap = function(a) return unsigned(bswap(a)) end,
	extract = function(a, from, width) return floor(a % 4294967296 / 2 ^ from) % 2 ^ (width or 1) end,
	replace = function(a, value, from, width)
		local mask = 2 ^ (width or 1) - 1
		return unsigned(bor(band(a, bnot(lshift(mask, from))), lshift(band(value, mask), from)))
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

-- Lets LuaJIT unroll larger loops inside the code it compiles. By default it gives up on those, and then on the code around them.
jit.opt.start("loopunroll=60", "instunroll=16")

-- Not for scripts: `ffi` can touch any memory.
bit, jit, __ffi = nil, nil, nil
