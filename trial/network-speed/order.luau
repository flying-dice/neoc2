local client, server = require("@lute/net/client"), require("@lute/net/server")
local fs, task = require("@lute/fs"), require("@lute/task")
local function busy(s) local t = os.clock() while os.clock() - t < s do end end
local s = server.serve({ port = 0, hostname = "127.0.0.1", handler = function(r) print("asked") return "yes" end })
local url = "http://127.0.0.1:" .. s.port
task.spawn(function() client.request(url) print("got it") end)
task.spawn(function() fs.type("g") print("file") end)
task.delay(0, print, "t")
busy(0.3)
task.wait(0.3)
s:close()
