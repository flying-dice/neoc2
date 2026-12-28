local fs, task, process, io = require("@lute/fs"), require("@lute/task"), require("@lute/process"), require("@lute/io")
local function busy(s) local t = os.clock() while os.clock() - t < s do end end
task.spawn(function() process.run({"true"}) print("p") end)
task.spawn(function() print("in", #io.read()) end)
task.delay(0, print, "t")
busy(0.3)
task.spawn(function() fs.stat("g") print("stat") end)
busy(0.2)
