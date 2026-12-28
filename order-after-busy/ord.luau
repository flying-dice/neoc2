local fs, task, process = require("@lute/fs"), require("@lute/task"), require("@lute/process")
local h h = fs.watch("g", function(name, e) print("event", name) end)
task.spawn(process.run, {"sh", "-c", ": > g/b"})
local t = os.clock() while os.clock() - t < 0.6 do end
task.wait(0.2) print("waited")
task.wait(0.2)
h:close()
