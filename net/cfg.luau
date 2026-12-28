local net = require("@lute/net")
local task = require("@lute/task")
local serve = net.server.serve
local dir = "/tmp/f/net/tls/"
local function h() return "x" end
local want = tonumber(require("@lute/process").args[2])
local count = 0
local function try(n, f, ...) count += 1 if count ~= want then return end local r = table.pack(pcall(f, ...)) print(n, "=>", r[1], if r[1] then (if type(r[2]) == "table" then `{r[2].hostname} {if r[2].port > 20000 then "port" else r[2].port} {type(r[2].close)} {pcall(r[2].close)}` else tostring(r[2])) else r[2]) end
try("none", serve) try("number", serve, 5) try("text", serve, "x") try("empty", serve, {}) try("handler text", serve, { handler = "x" })
try("function", serve, h)
try("websocket only", serve, { port = 0, websocket = {} }) try("websocket text", serve, { port = 0, websocket = "x" })
try("port 0", serve, { port = 0, handler = h }) try("port text", serve, { port = "0", handler = h }) try("port word", serve, { port = "x", handler = h }) try("port fraction", serve, { port = 0.9, handler = h })
try("port minus", serve, { port = -1, handler = h }) try("port 70000", serve, { port = 70000, handler = h }) try("port 65536", serve, { port = 65536, handler = h }) try("port 2^40", serve, { port = 2 ^ 40, handler = h })
for _, n in { "localhost", "0.0.0.0", "::", "::1", "", "no-such-host.invalid", "8.8.8.8", "127.0.0.2", "[::1]", 5 } do try("host " .. tostring(n), serve, { port = 0, hostname = n, handler = h }) end
try("host bool", serve, { port = 0, hostname = true, handler = h })
local s = serve({ port = 18000 + want, handler = h })
try("used", serve, { port = 18000 + want, handler = h }) try("used reuse", serve, { port = 18000 + want, handler = h, reuseport = true })

s.close()
local a = serve({ port = 18000 + want, handler = h, reuseport = true }) try("both reuse", serve, { port = 18000 + want, handler = h, reuseport = true }) a.close()
for n, t in { empty = {}, cert_only = { certfilename = dir .. "self.pem" }, number = { certfilename = 5, keyfilename = 5 }, ok = { certfilename = dir .. "self.pem", keyfilename = dir .. "self.key" }, missing = { certfilename = "/nope", keyfilename = "/nope" }, wrong_key = { certfilename = dir .. "self.pem", keyfilename = dir .. "ca.key" }, bad = { certfilename = dir .. "ext", keyfilename = dir .. "ext" }, ca = { certfilename = dir .. "self.pem", keyfilename = dir .. "self.key", cafilename = dir .. "ca.pem" }, ca_missing = { certfilename = dir .. "self.pem", keyfilename = dir .. "self.key", cafilename = "/nope" }, pass_unneeded = { certfilename = dir .. "self.pem", keyfilename = dir .. "self.key", passphrase = "x" }, pass_none = { certfilename = dir .. "self.pem", keyfilename = dir .. "enc.key" }, pass_wrong = { certfilename = dir .. "self.pem", keyfilename = dir .. "enc.key", passphrase = "x" }, pass_right = { certfilename = dir .. "self.pem", keyfilename = dir .. "enc.key", passphrase = "secret" } } do try("tls " .. n, serve, { port = 0, handler = h, tls = t }) end
try("tls text", serve, { port = 0, handler = h, tls = "x" })
if want ~= 0 then require('@lute/process').exit(0) end
-- closing
local s2 = serve({ port = 0, handler = h }) print("close", s2.close()) print("close again", s2.close()) print("close self", s2:close())
local r
r = serve({ port = 0, handler = function(q) if q.path == "/closes" then r.close() return "closed" end if q.path == "/slow" then task.wait(0.1) end return q.path end })
local base = `http://127.0.0.1:{r.port}`
local function get(p) local ok, x = pcall(net.client.request, base .. p) return if ok then `{x.status} {x.body}` else string.gsub(x, "%d%d%d%d+", "PORT") end
print("before", get("/a"))
task.spawn(function() print("slow", get("/slow")) end) task.wait(0.03) print("closing", r.close()) task.wait(0.2) print("after", get("/b"))
r = serve({ port = 0, handler = function(q) r.close() return "closed" end }) base = `http://127.0.0.1:{r.port}` print("in handler", get("/closes")) print("then", get("/b"))
print("done")
