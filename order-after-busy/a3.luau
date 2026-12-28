local fs, task, vm = require("@lute/fs"), require("@lute/task"), require("@lute/vm")
local v = vm.create("./v")
v.f(1)
task.spawn(function() fs.stat("g") print("stat") end)
task.spawn(function() v.f(1) print("vm") end)
task.delay(0.1, print, "delay")
local t = os.clock() while os.clock() - t < 0.5 do end
