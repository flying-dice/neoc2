-- Asks the server of peer.c. The port is in the variable PEER.
local net, task = require("@lute/net"), require("@lute/task")
local url = "http://127.0.0.1:" .. require("@lute/process").env.PEER .. "/"
local function time(name, work) local start = os.clock() work() print(name, (os.clock() - start) * 1000) end
time("ask 1,000 times over HTTP, one after the other", function() for _ = 1, 1000 do assert(net.client.request(url).body == "pears") end end)
time("ask 1,000 times over HTTP at once", function()
	local left, me = 1000, coroutine.running()
	for _ = 1, 1000 do task.spawn(function() assert(net.client.request(url).body == "pears") left -= 1 if left == 0 then task.defer(me) end end) end
	coroutine.yield()
end)
