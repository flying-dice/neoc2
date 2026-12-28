local process = require("@lute/process")
local real = require("@lute/net")
local function request(...)
	local u, o = ...
	if select("#", ...) == 0 then error("missing argument #1 to 'request' (string expected)", 2) end
	if type(u) ~= "string" and type(u) ~= "number" then error(`invalid argument #1 to 'request' (string expected, got {type(u)})`, 2) end
	local method, body, headers = "GET", "", {}
	local function text(v) return type(v) == "string" or type(v) == "number" end
	if type(o) == "table" then
		if text(o.method) then method = tostring(o.method) end if text(o.body) then body = tostring(o.body) end
		if type(o.headers) == "table" then for k, v in o.headers do if type(k) == "number" then error("invalid key to 'next'", 0) end if text(v) then table.insert(headers, `{k}: {v}`) end end end
	end
	local f = "/tmp/curlp/t/release/req"
	local args = { f, tostring(u), method, body, table.unpack(headers) }
	for i, a in args do args[i] = string.split(a, "\0")[1] end
	local r = process.run(args)
	local kind, rest = string.match(r.stdout, "^(%w+)\n(.*)$")
	if kind == "err" then error("network request failed: " .. rest, 0) end
	if not kind then error("FAILED " .. r.stderr, 0) end
	local status, hh, hb = string.match(rest, "^(%d+)\n(%x*) (%x*)$")
	local function un(h) return (string.gsub(h, "%x%x", function(c) return string.char(tonumber(c, 16)) end)) end
	local map = {}
	for _, line in string.split(un(hh), "\n") do
		local k, v = string.match(line, "^([^:]*):[ \t]*(.-)[ \t]*$")
		if k and k ~= "" then map[k] = if map[k] then map[k] .. ", " .. v else v end
	end
	return { status = tonumber(status), ok = tonumber(status) >= 200 and tonumber(status) < 300, headers = map, body = un(hb) }
end
return { client = { request = request, websocket = function() end }, server = { serve = function() end } }
