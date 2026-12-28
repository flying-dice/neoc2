local fs, task, process = require("@lute/fs"), require("@lute/task"), require("@lute/process")
local function busy(s) local t = os.clock() while os.clock() - t < s do end end
local a = task.spawn(function() process.run({"true"}) print("never") end)
task.spawn(function() process.run({"false"}) print("second") end)
task.spawn(function() print(pcall(fs.stat, "none")) end)
task.delay(0, print, "t")
busy(0.2)
coroutine.close(a)
