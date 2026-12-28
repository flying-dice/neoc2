local net = require("@lute/net") local task = require("@lute/task")
local want = tonumber(require("@lute/process").args[2])
local r
local function start(f) r = net.server.serve({ port = 0, handler = f }) return `http://127.0.0.1:{r.port}` end
local function get(b, p) local ok, x = pcall(net.client.request, b .. p) return if ok then `{x.status} {x.body}` else (string.gsub(x, "%d%d%d%d+", "PORT")) end
if want == 1 then local s = start(function() return "x" end) print("close", r.close(), r.close(), r:close()) print("after", get(s, "/"))
elseif want == 2 then local s = start(function(q) task.wait(0.1) return "slow" end) task.spawn(function() print("slow", get(s, "/")) end) task.wait(0.04) print("closing", r.close()) task.wait(0.3) print("end")
elseif want == 3 then local s = start(function(q) local c = r.close() return "closed " .. tostring(c) end) print("in handler", get(s, "/")) print("then", get(s, "/"))
elseif want == 4 then local s = start(function(q) return "x" end) print(get(s, "/")) print("closing", r.close()) print("then", get(s, "/"))
elseif want == 5 then local s = start(function(q) task.wait(0.05) return "slow" .. q.path end) for i = 1, 3 do task.spawn(function() print(get(s, "/" .. i)) end) end task.wait(0.2) r.close()
elseif want == 6 then local s = start(function(q) return "x" end) task.delay(0.1, function() r.close() print("closed") end) print("main ends") end
print("done")
