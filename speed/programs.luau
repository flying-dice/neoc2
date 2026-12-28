local process, task = require("@lute/process"), require("@lute/task")
local function time(name, work) local start = os.clock() work() print(name, (os.clock() - start) * 1000) end
time("start 200 programs, one after the other", function() for _ = 1, 200 do assert(process.run({ "/bin/true" }).ok) end end)
time("start 200 programs at once", function()
	local left, me = 200, coroutine.running()
	for _ = 1, 200 do task.spawn(function() assert(process.run({ "/bin/true" }).ok) left -= 1 if left == 0 then task.defer(me) end end) end
	coroutine.yield()
end)
time("read 32 MB that a program prints", function() assert(#process.run({ "head", "-c", "33554432", "/dev/zero" }).stdout == 33554432) end)
