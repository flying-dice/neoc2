-- What `@lute/net/client` makes of the answers in `net-client-answers.txt`, and what it sends: `/echo` gives that back. `lute_net.rs` answers, says at
-- which port, and compares the output with that of Lute 1.0.0.
local fs = require("@std/fs")
local net = require("@lute/net")
local process = require("@lute/process")

local port = process.args[2]
local base = "http://127.0.0.1:" .. port

local function quoted(text: string): string
	local shown = string.gsub(string.gsub(text, port, "PORT"), "after %d+ ms", "after N ms")
	if #shown > 900 then
		shown = string.sub(shown, 1, 300) .. `...{#shown}`
	end
	return (string.gsub(string.format("%q", shown), "\\\n", "\\n"))
end

local function show(value: any): string
	if type(value) ~= "table" then
		return `{typeof(value)} {quoted(tostring(value))}`
	end
	local headers, fields = {}, {}
	for name, text in value.headers do
		table.insert(headers, `{quoted(name)}={quoted(text)}`)
	end
	for name in value do
		table.insert(fields, name)
	end
	table.sort(headers)
	table.sort(fields)
	local all = if #headers > 30 then #headers else table.concat(headers, ",")
	local kinds = `{table.isfrozen(value)} {table.isfrozen(value.headers)} {getmetatable(value) ~= nil}`
	return `{value.status} {value.ok} {quoted(value.body)} \{{all}} {table.concat(fields, " ")} {kinds}`
end

local function try(name: string, ...: any)
	local results = table.pack(pcall(net.client.request, ...))
	print(`{name} => {results.n} {results[1]} {show(results[2])}`)
end

for _, line in string.split(fs.readFileToString("net-client-answers.txt"), "\n") do
	local path = string.match(line, "^(/%S+) => ")
	if path then
		try("GET " .. path, base .. path)
	end
end

for _, code in { "301", "302", "303", "307", "308" } do
	for _, method in { "POST", "PUT", "GET", "DELETE" } do
		local headers = { Authorization = "t", X = "y" }
		try(`{method} {code} with a body`, `{base}/r{code}`, { method = method, body = "abc", headers = headers })
		try(`{method} {code}`, `{base}/r{code}`, { method = method })
	end
end
local headers = { Authorization = "t", Cookie = "c", X = "y" }
try("POST to another host", base .. "/rother", { method = "POST", body = "abc", headers = headers })

for _, method in { "get", "post", "PUT", "OPTIONS", "FOO", "a b", "", "TRACE" } do
	try(`method {quoted(method)}`, base .. "/echo", { method = method })
end

local OPTIONS: { { any } } = {
	{ "method is a number", { method = 5 } },
	{ "method is true", { method = true } },
	{ "body without method", { body = "x" } },
	{ "empty body", { method = "POST", body = "" } },
	{ "body is a number", { method = "POST", body = 5 } },
	{ "body with a zero byte", { method = "POST", body = "a\0b" } },
	{ "body is a table", { method = "POST", body = {} } },
	{ "body of 2 MB", { method = "POST", body = string.rep("a", 2000000) } },
	{ "headers is a text", { headers = "x" } },
	{ "unknown option", { foo = 1 } },
}
local HEADERS: { { any } } = {
	{ "Content-Type", "a/b" },
	{ "Content-Length", "2" },
	{ "Host", "h" },
	{ "User-Agent", "me" },
	{ "Accept", "x" },
	{ "Accept", "" },
	{ "X", "" },
	{ "X", 5 },
	{ "X", {} },
	{ 1, "X: y" },
	{ "X", "a\r\nY: b" },
	{ "X", "ä\1" },
	{ "X", "a\0b" },
	{ "X y", "1" },
	{ "X:", "1" },
	{ "X;", "" },
	{ "", "1" },
	{ "X", "  a  " },
	{ "Accept-Encoding", "gzip" },
	{ "Connection", "close" },
	{ "Transfer-Encoding", "chunked" },
	{ "Expect", "100-continue" },
}
for _, option in OPTIONS do
	try("option " .. option[1], base .. "/echo", option[2])
end
for _, header in HEADERS do
	local name = if type(header[2]) == "table" then `header {header[1]}: a table` else `header {quoted(`{header[1]}: {header[2]}`)}`
	try(name, base .. "/echo", { method = "POST", body = "xyz", headers = { [header[1]] = header[2] } })
end

local URLS = {
	"", "x", `127.0.0.1:{port}/echo`, `HTTP://127.0.0.1:{port}/echo`, base .. "/echo?a b", base .. "/echo#x", base .. "/a/../echo", base .. "/./echo",
	base .. "/%zz", base .. "/a b", `http://u:p@127.0.0.1:{port}/echo`, `http://u@127.0.0.1:{port}/echo`, "ftp://127.0.0.1:1/", "gopher://127.0.0.1:1/",
	"foo://x", "http://", "http:///x", "http://127.0.0.1:99999/", "http://127.0.0.1:x/", "http://127.0.0.1:1/", "http://[", "http://a b/",
	`http://127.1:{port}/echo`, `http://2130706433:{port}/echo`, `http://localhost:{port}/echo`, `https://127.0.0.1:{port}/echo`, " " .. base,
	base .. "/echo\nx", base .. "/echo\0x", `http:/127.0.0.1:{port}/echo`, `http:127.0.0.1:{port}`, "dict://127.0.0.1:1/", `ws://127.0.0.1:{port}/echo`,
	base .. "/echo?", base .. "/echo?ä=ö",
}
for _, url in URLS do
	try(`url {quoted(url)}`, url)
end

local request: any = net.client.request
local CALLS: { () -> any } = {
	function()
		return request()
	end,
	function()
		return request({})
	end,
	function()
		return show(request(base .. "/echo", "x"))
	end,
	function()
		return show(request(base .. "/echo", nil))
	end,
	function()
		return show(request(base .. "/echo", {}, 1))
	end,
}
for place, call in CALLS do
	print(`call {place} =>`, pcall(call))
end
