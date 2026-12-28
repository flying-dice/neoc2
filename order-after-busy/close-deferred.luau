local fs, task, process = require("@lute/fs"), require("@lute/task"), require("@lute/process")
local n = 0 local h
h = fs.watch("g", function() n += 1 end)
task.spawn(process.run, {"sh", "-c", "mkdir g/b1"})
local t = os.clock() while os.clock() - t < 0.7 do end
task.defer(function() h:close() end)
task.wait(0.01) task.wait(0.2) print("n", n)
