local fs, task, process = require("@lute/fs"), require("@lute/task"), require("@lute/process")
local function busy(s) local t = os.clock() while os.clock() - t < s do end end
task.spawn(function() process.run({"sh","-c","sleep 0.2"}) print("p0.2") end)
task.spawn(function() process.run({"sh","-c","sleep 0.1"}) print("p0.1") end)
task.spawn(function() process.run({"sleep", "0"}) print("p0") end)
busy(0.3)
task.spawn(function() fs.stat("g") print("stat") end)
task.delay(0, print, "t")
busy(0.2)
