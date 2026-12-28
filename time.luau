local time = require("@lute/time")
local d = time.duration
local function show(v)
	if type(v) == "number" then return string.format("%.17g", v) end
	if typeof(v) == "duration" or (type(v) == "table" or type(v)=="userdata") and pcall(function() return v:subsecnanos() end) then return "D" .. tostring(v) end
	if type(v)=="string" then return string.format("%q", v) end
	if type(v)=="boolean" or v==nil then return tostring(v) end
	return typeof(v)
end
local function try(name, f, ...)
	local r = table.pack(pcall(function(...) return f(...) end, ...))
	local text
	if r[1] then
		local parts = {}
		for i = 2, r.n do parts[#parts+1] = show(r[i]) end
		text = table.concat(parts, " ")
	else
		text = "ERR " .. (tostring(r[2]):gsub("^[^:]*:(%d+): ", "%1 "))
	end
	print(name .. " => " .. text)
end
local values = { 0, -0, 1, 0.5, 1.2, 1.5, 0.1, 0.3, 0.7, 1e-9, 1e-10, 999, 999.999, 999.9999999, 1000, 1000.5, 999999, 999999.5, 999999.9999, 1000000, 1000001, 1000000.3,
	999999999, 999999999.5, 1e9, 1e9+1, 1500000000, 2147483647, 2147483648, 3e9, 1e10, 1e10+0.3, 9007199254, 9007199254.740993, 9007199255.5, 1e11+0.7, 1e12, 123456789012.345, 1e13+0.1, 9.2e12, 9.3e12, 1e14, 1e15, 2^53, 2^53+2, 1e16, 1e18, 9.2e18, 2^63, 1e19, 1e20, 1e300,
	-1, -0.5, -1e-10, -1000, -1e10, math.huge, -math.huge, 0/0,
	"1.5", "0x10", " 2 ", "abc", "", "-1", "1e3", true, {}, function() end, buffer.create(1), vector.create(1,2,3) }
local names = { "nanoseconds", "microseconds", "milliseconds", "seconds", "minutes", "hours", "days", "weeks" }
for _, n in names do
	for _, v in values do try(n .. "(" .. show(v) .. ")", d[n], v) end
	try(n .. "()", d[n]); try(n .. "(nil)", d[n], nil); try(n .. "(1,2)", d[n], 1, 2); try(n .. "(D)", d[n], d.seconds(1)); try(n.."(I)", d[n], time.now())
end
local few = { 0, 1, 1.9, -0.5, -1, 999999999, 1e9, 2.5e9, 2147483647, 2147483648, 1e15, 2^53, 0/0, math.huge, "3", "0.5", "x", true }
for _, a in few do for _, b in few do try(`create({show(a)},{show(b)})`, d.create, a, b) end end
try("create()", d.create); try("create(1)", d.create, 1); try("create(nil,1)", d.create, nil, 1); try("create(1,nil)", d.create, 1, nil); try("create(-1)", d.create, -1); try("create(1,2,3)", d.create,1,2,3)
local durations = { d.create(0,0), d.create(0,1), d.create(0,999999999), d.create(1,0), d.create(1,500000000), d.create(59,999999999), d.create(86399,999999999), d.create(604799,999999999), d.create(8639999,999999999), d.create(31535999,999999999), d.create(2147483647,999999999), d.seconds(1e10), d.seconds(12345678901), d.nanoseconds(123456789), d.milliseconds(9e12+123), d.weeks(5000.123), d.days(3.3), d.seconds(4e9+0.123456) }
local methods = { "toNanoseconds", "toMicroseconds", "toMilliseconds", "toSeconds", "toMinutes", "toHours", "toDays", "toWeeks", "subsecnanos", "subsecmicros", "subsecmillis" }
for _, m in methods do
	for _, x in durations do try(`{x}:{m}`, x[m], x) end
	local f = durations[1][m]
	for _, w in { 1, "x", true, {}, time.now() } :: {any} do try(`{m} bad {typeof(w)}`, f, w) end
	try(m .. "()", f); try(m .. "(nil)", f, nil)
end
local factors = { 0, 1, 2, 3, 7, 0.5, 0.1, 0.7, 1.5, 1/3, 1e-9, 1e-20, 1e3, 1e6, 1e9, -1, -0.5, 0/0, math.huge, "2", "0.5", "x", nil, true }
for _, x in durations do
	for i = 1, 24 do
		local f = factors[i]
		try(`{x} * {show(f)}`, function() return x * f end)
		try(`{x} / {show(f)}`, function() return x / f end)
	end
end
for _, x in durations do for _, y in durations do
	try(`{x}+{y}`, function() return x+y end) try(`{x}-{y}`, function() return x-y end)
	try(`{x} cmp {y}`, function() return x==y, x<y, x<=y, x>y, x>=y, x~=y end)
end end
local x, i = d.seconds(1.5), time.now()
local others = { 1, "1", "x", {}, true, i, buffer.create(1), vector.zero } :: {any}
others[9] = nil
for k = 1, 9 do local o = others[k]
	local n = typeof(o)
	try("D+"..n, function() return x+o end) try(n.."+D", function() return o+x end)
	try("D-"..n, function() return x-o end) try(n.."-D", function() return o-x end)
	try("D*"..n, function() return x*o end) try(n.."*D", function() return o*x end)
	try("D/"..n, function() return x/o end) try(n.."/D", function() return o/x end)
	try("D//"..n, function() return x//o end) try("D%"..n, function() return x%o end) try("D^"..n, function() return x^o end)
	try("D=="..n, function() return x==o end) try("D<"..n, function() return x<o end) try("D<="..n, function() return x<=o end)
	try("D.."..n, function() return x..o end)
	if typeof(o) ~= "instant" then
	try("I-"..n, function() return i-o end) try(n.."-I", function() return o-i end)
	try("I+"..n, function() return i+o end) try("I<"..n, function() return i<o end) try("I=="..n, function() return i==o end) end
	if typeof(o) ~= "instant" then try("since "..n, time.since, o) try("elapsed "..n, i.elapsed, o) end
end
try("i-i", function() return i-i end) try("i+i", function() return i+i end) try("i cmp", function() return i==i,i<i,i<=i end)
try("since()", time.since) try("elapsed()", i.elapsed) try("-D", function() return -x end) try("#D", function() return #x end) try("D()", function() return x() end)
try("D.foo", function() return x.foo end) try("I.foo", function() return i.foo end) try("D.foo=", function() x.foo=1 end) try("I.foo=", function() i.foo=1 end)
try("typeof", function() return typeof(x), typeof(i), typeof(getmetatable(x)), typeof(getmetatable(i)) end)
try("type", function() return type(x), type(i) end) try("mt", function() return getmetatable(x), getmetatable(i) end)
try("setmt", function() return setmetatable(x, {}) end) try("iter", function() for k in x do end end)
try("rawlen", function() return next(x) end) try("table.isfrozen", function() return table.isfrozen(time), table.isfrozen(d) end)
for _, t in { time, d } :: {any} do local ks = {} for k, v in t do ks[#ks+1] = k .. ":" .. type(v) end table.sort(ks) print(table.concat(ks, " ")) end
