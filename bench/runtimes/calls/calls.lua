local function fib(n)
	if n < 2 then
		return n
	end
	return fib(n - 1) + fib(n - 2)
end

local function work()
	return string.format("%.0f", fib(30))
end
