local task, vm = require("@lute/task"), require("@lute/vm")
local function time(name, work) local start = os.clock() work() print(name, (os.clock() - start) * 1000) end
time("spawn 200,000 functions", function() local n = 0 for _ = 1, 200000 do task.spawn(function() n += 1 end) end assert(n == 200000) end)
time("defer 200,000 functions", function() local n = 0 for _ = 1, 200000 do task.defer(function() n += 1 end) end while n < 200000 do task.wait() end end)
time("wait() 20,000 times", function() for _ = 1, 20000 do task.wait() end end)
time("1,000 coroutines wait() 50 times each", function()
	local left = 1000
	for _ = 1, 1000 do task.spawn(function() for _ = 1, 50 do task.wait() end left -= 1 end) end
	while left > 0 do task.wait() end
end)
time("create 50 VMs", function() for _ = 1, 50 do vm.create("./other") end end)
