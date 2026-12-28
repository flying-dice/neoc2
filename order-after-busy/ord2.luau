local fs, task, process = require("@lute/fs"), require("@lute/task"), require("@lute/process")
task.spawn(function() process.run({"true"}) print("process") end)
task.spawn(function() fs.stat("g") print("stat") end)
local t = os.clock() while os.clock() - t < 0.6 do end
task.wait(0.2) print("waited")
